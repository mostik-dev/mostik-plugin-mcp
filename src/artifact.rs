//! What messages point at: a ticket, a page, a file, by one ID however each message writes it.

use mostik_plugin_api::MessageView;

use crate::text::{fold, word_char};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    /// `ticket:PAY-12`, `url:wiki.ru/pay`, `file:схема.png`.
    pub id: String,
    /// As it was written.
    pub shown: String,
}

/// How a message points at an artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Points {
    Exactly,
    /// The same page with other parameters, or one below it.
    Near,
    No,
}

/// Keys of a ticket's form that are none.
const NOT_TICKETS: &[&str] = &[
    "UTF", "SHA", "ISO", "RFC", "HTTP", "TLS", "SSL", "MD", "AES", "RSA", "GPT", "CVE", "IPV", "COVID",
];

/// What an agent names: a ticket, a page or else a file.
pub fn artifact(s: &str) -> Artifact {
    let s = s.trim();
    let host_first = s
        .split_once('/')
        .is_some_and(|(host, _)| host.contains('.') && !host.contains(' '));
    let is_page = s.contains("://") || host_first || fold(s).starts_with("www.");
    if is_page {
        return page_or_ticket(s);
    }
    // A file's name may look like a key: `report-2026.pdf`.
    if named_file(s) {
        return file(s);
    }
    match tickets(s).into_iter().next() {
        Some(key) => ticket(key),
        None => file(s),
    }
}

fn ticket(key: String) -> Artifact {
    Artifact {
        id: format!("ticket:{key}"),
        shown: key,
    }
}

/// A page, or the ticket a tracker's page ends in: `https://tracker.ya.ru/PAY-12`. A key inside a path
/// (`/TEAM-2026/page`) is a part of the page's address.
fn page_or_ticket(s: &str) -> Artifact {
    let address = s.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    let last = address.rsplit('/').next().unwrap_or_default();
    match tickets(last).into_iter().next() {
        Some(key) if fold(&key) == fold(last) && address.contains('/') => ticket(key),
        _ => page(s),
    }
}

/// Whether `s` is a file's name by its extension: a dot and one to five letters and digits, a letter among them.
fn named_file(s: &str) -> bool {
    s.rsplit_once('.').is_some_and(|(name, ext)| {
        !name.trim().is_empty()
            && (1..=5).contains(&ext.len())
            && ext.bytes().all(|b| b.is_ascii_alphanumeric())
            && ext.bytes().any(|b| b.is_ascii_alphabetic())
    })
}

fn file(s: &str) -> Artifact {
    Artifact {
        id: format!("file:{}", fold(s.trim())),
        shown: s.trim().to_owned(),
    }
}

/// A page without its scheme, `www.`, fragment, trailing slash and marketing parameters.
fn page(s: &str) -> Artifact {
    let folded = fold(s);
    let bare = folded.split_once("://").map_or(folded.as_str(), |(_, rest)| rest);
    let bare = bare.strip_prefix("www.").unwrap_or(bare);
    let bare = bare.split('#').next().unwrap_or_default();
    let (path, query) = bare.split_once('?').unwrap_or((bare, ""));
    let kept: Vec<&str> = query
        .split('&')
        .filter(|p| {
            let name = p.split('=').next().unwrap_or_default();
            !p.is_empty() && !name.starts_with("utm_") && !matches!(name, "from" | "source" | "ref" | "t" | "s")
        })
        .collect();
    let mut id = format!("url:{}", path.trim_end_matches('/'));
    if !kept.is_empty() {
        id = format!("{id}?{}", kept.join("&"));
    }
    Artifact {
        id,
        shown: s.to_owned(),
    }
}

/// The ticket keys of `s` (`ABC-123`), their names in capitals.
fn tickets(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = Vec::new();
    for start in 0..chars.len() {
        let joined = start > 0 && (chars[start - 1].is_alphanumeric() || matches!(chars[start - 1], '_' | '-'));
        if joined || !chars[start].is_ascii_alphabetic() {
            continue;
        }
        let dash = start + chars[start..].iter().take_while(|c| name(**c)).count();
        let digits = chars
            .get(dash + 1..)
            .unwrap_or_default()
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        let end = dash + 1 + digits;
        let goes_on = chars.get(end).is_some_and(|c| c.is_alphanumeric() || *c == '_')
            || chars.get(end) == Some(&'-') && chars.get(end + 1).is_some_and(|c| c.is_alphanumeric());
        if chars.get(dash) != Some(&'-') || !(2..=12).contains(&(dash - start)) || !(1..=7).contains(&digits) || goes_on
        {
            continue;
        }
        let key: String = chars[start..dash].iter().collect::<String>().to_uppercase();
        if !NOT_TICKETS.contains(&key.as_str()) {
            out.push(format!("{key}-{}", chars[dash + 1..end].iter().collect::<String>()));
        }
    }
    out
}

/// What a word of a message points at: the pages in it (a tracker's page is its ticket), tickets written
/// beside them, in capitals unless `any_case`, or the word as a page without its scheme.
fn pointed(word: &str, any_case: bool) -> Vec<Artifact> {
    let mut out = Vec::new();
    let keys = |s: &str, out: &mut Vec<Artifact>| {
        let found = tickets(s)
            .into_iter()
            .filter(|key| any_case || s.contains(key.as_str()));
        out.extend(found.map(ticket));
    };
    let mut rest = word;
    while let Some(at) = rest.find("://") {
        let start = rest[..at]
            .char_indices()
            .rev()
            .find(|(_, c)| !c.is_ascii_alphanumeric())
            .map_or(0, |(i, c)| i + c.len_utf8());
        let end = at + 3 + address_len(&rest[at + 3..]);
        keys(&rest[..start], &mut out);
        // Markup opened before the scheme is closed at the end of the address, in the same signs.
        let opening: String = rest[..start]
            .chars()
            .rev()
            .take_while(|c| "*_~`".contains(*c))
            .collect();
        // The scanner may have stopped inside the closing signs: those that the rest of the word completes.
        // The end of a sentence after the closing signs is not of the address.
        let raw = rest[start..end].trim_end_matches(['.', ',', ';', '!', ':', '?']);
        let tail = &rest[start + raw.len()..];
        let closing = (1..=opening.len())
            .rev()
            .find(|&k| raw.ends_with(&opening[..k]) && tail.starts_with(&opening[k..]));
        let address = &raw[..raw.len() - closing.unwrap_or(0)];
        let address = bare_word(address);
        if address.split_once("://").is_some_and(|(_, host)| !host.is_empty()) {
            out.push(page_or_ticket(address));
        }
        rest = &rest[end..];
    }
    let rest = bare_word(rest);
    match bare_page(rest) {
        true => out.push(page_or_ticket(rest)),
        false => keys(rest, &mut out),
    }
    out
}

/// How long the address after `://` is: up to a sign that is not of an address, or a bracket that
/// closes one opened before it.
fn address_len(s: &str) -> usize {
    let (mut round, mut square) = (0usize, 0usize);
    for (i, c) in s.char_indices() {
        match c {
            '(' => round += 1,
            '[' => square += 1,
            ')' if round == 0 => return i,
            ',' if round == 0 && square == 0 => return i,
            ']' if square == 0 => return i,
            ')' => round -= 1,
            ']' => square -= 1,
            '<' | '>' | '"' | '\'' | '`' | '«' | '»' | '|' => return i,
            '*' if s[i..].starts_with("**") => return i,
            _ => {}
        }
    }
    s.len()
}

/// A word without the signs of the sentence around it, and without markup that wraps it on both sides.
fn bare_word(word: &str) -> &str {
    const SENTENCE: [char; 15] = [
        '(', ')', '[', ']', '<', '>', '«', '»', '"', '\'', '.', ',', ';', '!', ':',
    ];
    let mut w = word.trim_matches(SENTENCE);
    let marks = |s: &str| s.chars().take_while(|c| "*`_~".contains(*c)).count();
    let pair = marks(w)
        .min(marks(&w.chars().rev().collect::<String>()))
        .min(w.len() / 2);
    if pair > 0 {
        w = w[pair..w.len() - pair].trim_matches(SENTENCE);
    }
    w
}

/// An address without its scheme: `www.` and a host, or a host whose last part is of letters, and a path.
fn bare_page(word: &str) -> bool {
    let (host, path) = word.split_once('/').unwrap_or((word, ""));
    let top = host.rsplit_once('.').map_or("", |(_, top)| top);
    let named = top.chars().count() >= 2 && top.chars().all(char::is_alphabetic);
    named && (!path.is_empty() || fold(host).starts_with("www."))
}

/// Whether `text` names `name` as a whole: `a.txt` is not in `data.txt`.
fn named_in(text: &str, name: &str) -> bool {
    !name.is_empty()
        && text
            .match_indices(name)
            .any(|(at, _)| !text[..at].ends_with(word_char) && !text[at + name.len()..].starts_with(word_char))
}

/// Whether a word may point at a ticket or a page at all: most words do not, and are not taken apart.
fn may_point(word: &str) -> bool {
    let (mut sign, mut dot) = (false, false);
    for &b in word.as_bytes() {
        match b {
            b'-' | b'/' => {
                sign = true;
                break;
            }
            b'.' => dot = true,
            _ => {}
        }
    }
    sign || dot && word.as_bytes().windows(4).any(|w| w.eq_ignore_ascii_case(b"www."))
}

/// The texts of a message that are written in it: its own, its quote's and forwards'.
fn texts(m: &MessageView) -> impl Iterator<Item = &str> {
    std::iter::once(m.text.as_str()).chain(m.quote.iter().chain(&m.forwarded).map(|q| q.text.as_str()))
}

impl Artifact {
    /// Whether `m` points at it, or at something near.
    pub fn is_in(&self, m: &MessageView) -> Points {
        let named = |name: &str| m.files.iter().any(|f| fold(f.trim()) == name);
        if self.id.strip_prefix("file:").is_some_and(named) {
            return Points::Exactly;
        }
        if self.id.starts_with("ticket:") {
            // A key counts however it is written, but not inside a page's path: there it is the page's.
            let has = texts(m)
                .flat_map(str::split_whitespace)
                .filter(|w| may_point(w))
                .flat_map(|w| pointed(w, true))
                .any(|a| a.id == self.id);
            return if has { Points::Exactly } else { Points::No };
        }
        if let Some(name) = self.id.strip_prefix("file:") {
            return match texts(m).any(|t| named_in(&fold(t), name)) {
                true => Points::Exactly,
                false => Points::No,
            };
        }
        let mut near = Points::No;
        for a in texts(m)
            .flat_map(str::split_whitespace)
            .filter(|w| may_point(w))
            .flat_map(|w| pointed(w, false))
        {
            match self.near(&a) {
                Points::Exactly => return Points::Exactly,
                Points::Near => near = Points::Near,
                Points::No => {}
            }
        }
        near
    }

    fn near(&self, other: &Artifact) -> Points {
        if other.id == self.id {
            return Points::Exactly;
        }
        let path = |a: &Artifact| {
            a.id.strip_prefix("url:")
                .map(|p| p.split('?').next().unwrap_or(p).to_owned())
        };
        match (path(self), path(other)) {
            (Some(own), Some(other)) if other == own || other.starts_with(&format!("{own}/")) => Points::Near,
            _ => Points::No,
        }
    }

    /// What the server's search finds it by: of a page, the last part of its path, and the page.
    pub fn queries(&self) -> Vec<String> {
        let Some(page) = self.id.strip_prefix("url:") else {
            return vec![self.shown.clone()];
        };
        let path = page.split('?').next().unwrap_or_default();
        let last = path.split('/').skip(1).filter(|p| p.chars().count() > 2).last();
        last.map(str::to_owned).into_iter().chain([page.to_owned()]).collect()
    }
}

/// The artifacts a message points at, each once, at most fifty.
pub fn artifacts(m: &MessageView) -> Vec<Artifact> {
    let mut out: Vec<Artifact> = Vec::new();
    let found = texts(m)
        .flat_map(str::split_whitespace)
        .filter(|w| may_point(w))
        .flat_map(|w| pointed(w, false))
        .chain(m.files.iter().map(|f| file(f)));
    for a in found {
        if out.len() == 50 {
            break;
        }
        if !out.iter().any(|o| o.id == a.id) {
            out.push(a);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> MessageView {
        MessageView {
            text: text.into(),
            ..MessageView::default()
        }
    }

    #[test]
    fn a_ticket_is_one_however_it_is_written() {
        for s in ["PAY-12", "pay-12", "https://tracker.ya.ru/PAY-12", "см. PAY-12."] {
            assert_eq!(artifact(s).id, "ticket:PAY-12", "{s}");
        }
        for s in [
            "UTF-8",
            "sha-256",
            "PAY-",
            "-12",
            "a-1",
            "PAY-12a",
            "PAY-12-34",
            "2026-11",
            "x-PAY-12",
        ] {
            assert!(!artifact(s).id.starts_with("ticket:"), "{s}");
        }
    }

    #[test]
    fn a_page_is_one_however_it_is_written() {
        let id = artifact("https://wiki.ru/Pay/API/").id;
        for s in [
            "http://www.wiki.ru/pay/api",
            "wiki.ru/pay/api",
            "https://wiki.ru/pay/api?utm_source=x#part",
        ] {
            assert_eq!(artifact(s).id, id, "{s}");
        }
        assert_ne!(artifact("https://wiki.ru/pay/api?page=2").id, id);
        assert_eq!(
            artifact("https://wiki.ru/pay/api").queries(),
            ["api", "wiki.ru/pay/api"]
        );
        assert_eq!(artifact("https://wiki.ru").queries(), ["wiki.ru"]);
        assert_eq!(
            artifact("https://wiki.ru/pay/api?page=2").queries(),
            ["api", "wiki.ru/pay/api?page=2"]
        );
        assert_eq!(
            artifact("https://wiki.ru/TEAM-2026/plan").id,
            "url:wiki.ru/team-2026/plan"
        );
        assert_eq!(artifact("Макет v2.fig").id, "file:макет v2.fig");
        assert_eq!(artifact("report-2026.pdf").id, "file:report-2026.pdf");
        assert_eq!(artifact("PAY-12.").id, "ticket:PAY-12");
        for s in ["www.wiki.ru", "www.wiki.ru/"] {
            assert_eq!(artifact(s).id, "url:wiki.ru", "{s}");
            assert_eq!(artifact(s).is_in(&of(&format!("см. {s}."))), Points::Exactly, "{s}");
        }
    }

    #[test]
    fn a_message_says_what_it_points_at() {
        let m = MessageView {
            files: vec!["Схема.png".into()],
            ..of("Делаем по PAY-12 (https://wiki.ru/pay), а не по a-1; https://t.ru/CORE-7?x=1")
        };
        let ids: Vec<String> = artifacts(&m).into_iter().map(|a| a.id).collect();
        assert_eq!(
            ids,
            ["ticket:PAY-12", "url:wiki.ru/pay", "ticket:CORE-7", "file:схема.png"]
        );
        let is = |what: &str, m: &MessageView| artifact(what).is_in(m);
        assert_eq!(is("core-7", &m), Points::Exactly);
        assert_eq!(is("схема.png", &m), Points::Exactly);
        assert_eq!(is("PAY-1", &m), Points::No);
        assert_eq!(is("PAY-12", &of("по pay-12 и PAY-7/PAY-9")), Points::Exactly);
        assert_eq!(is("PAY-9", &of("по pay-12 и PAY-7/PAY-9")), Points::Exactly);
        let both: Vec<String> = artifacts(&of("PAY-7/PAY-9, PAY-8,PAY-10"))
            .into_iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(both, ["ticket:PAY-7", "ticket:PAY-9", "ticket:PAY-8", "ticket:PAY-10"]);
        let report = MessageView {
            files: vec!["report-2026.pdf".into()],
            ..of("")
        };
        assert_eq!(is("report-2026.pdf", &report), Points::Exactly);
        assert_eq!(is("PAY-12", &of("PAY-123 отменяем, pay-12a тоже")), Points::No);
        assert_eq!(is("схема.png", &of("смотри Схема.PNG в облаке")), Points::Exactly);
        assert_eq!(is("a.txt", &of("смотри data.txt")), Points::No);
        assert_eq!(is("a.txt", &of("смотри a.txt.")), Points::Exactly);
        assert_eq!(
            is("https://wiki.ru/TEAM-2026/plan", &of("см. wiki.ru/team-2026/plan")),
            Points::Exactly
        );
        assert_eq!(is("TEAM-2026", &of("см. https://wiki.ru/TEAM-2026/plan")), Points::No);
        for text in [
            "[PAY-12](https://wiki.ru/spec)",
            "PAY-12,https://wiki.ru/spec",
            "**https://tracker.ya.ru/PAY-12**",
        ] {
            assert_eq!(is("PAY-12", &of(text)), Points::Exactly, "{text}");
            assert!(artifacts(&of(text)).iter().any(|a| a.id == "ticket:PAY-12"), "{text}");
        }
        assert_eq!(
            is("https://wiki.ru/spec", &of("[PAY-12](https://wiki.ru/spec)")),
            Points::Exactly
        );
        let page = "https://wiki.ru/refund";
        assert_eq!(is(page, &of("см. wiki.ru/refund.")), Points::Exactly);
        assert_eq!(
            is(page, &of("[тут](https://wiki.ru/refund?utm_source=x)")),
            Points::Exactly
        );
        assert_eq!(is(page, &of("https://wiki.ru/refund?page=2")), Points::Near);
        assert_eq!(is(page, &of("https://wiki.ru/refund/api")), Points::Near);
        assert_eq!(is(page, &of("https://wiki.ru/refunds, и/или v1.2/v1.3")), Points::No);
    }
}
