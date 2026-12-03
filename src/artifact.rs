//! Tickets, pages and files mentioned in messages, normalized to one ID.

use mostik_plugin_api::MessageView;

use crate::text::{fold, word_char};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    /// `ticket:PAY-12`, `url:wiki.ru/pay`, `file:схема.png`.
    pub id: String,
    /// As it was written.
    pub shown: String,
}

/// How a message refers to an artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Points {
    Exactly,
    /// Same page with other parameters, or a subpage.
    Near,
    No,
}

/// Look like ticket keys but are not.
const NOT_TICKETS: &[&str] = &[
    "UTF", "SHA", "ISO", "RFC", "HTTP", "TLS", "SSL", "MD", "AES", "RSA", "GPT", "CVE", "IPV", "COVID",
];

/// Ticket, page, else file.
pub fn artifact(s: &str) -> Artifact {
    let s = s.trim();
    let host_first = s
        .split_once('/')
        .is_some_and(|(host, _)| host.contains('.') && !host.contains(' '));
    let is_page = s.contains("://") || host_first || fold(s).starts_with("www.");
    if is_page {
        return page_or_ticket(s);
    }
    // A file name may look like a key: `report-2026.pdf`.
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

/// A page, or the ticket ending a tracker URL: `https://tracker.ya.ru/PAY-12`.
/// A key inside a path (`/TEAM-2026/page`) is just part of the address.
fn page_or_ticket(s: &str) -> Artifact {
    let address = s.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    let last = address.rsplit('/').next().unwrap_or_default();
    match tickets(last).into_iter().next() {
        Some(key) if fold(&key) == fold(last) && address.contains('/') => ticket(key),
        _ => page(s),
    }
}

/// File extension: dot plus 1-5 alphanumerics with at least one letter.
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

/// Drops scheme, user info, `www.`, fragment, trailing slash and marketing parameters. Only the host is
/// in any case: a path or a parameter in another case may be another page.
fn page(s: &str) -> Artifact {
    let bare = s.split_once("://").map_or(s, |(_, rest)| rest);
    let bare = bare.split('#').next().unwrap_or_default();
    let (host, rest) = bare.split_at(bare.find(['/', '?']).unwrap_or(bare.len()));
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host).to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let kept: Vec<&str> = query
        .split('&')
        .filter(|p| {
            let name = p.split('=').next().unwrap_or_default().to_lowercase();
            !p.is_empty()
                && !name.starts_with("utm_")
                && !matches!(name.as_str(), "from" | "source" | "ref" | "t" | "s")
        })
        .collect();
    let mut id = format!("url:{host}{}", path.trim_end_matches('/'));
    if !kept.is_empty() {
        id = format!("{id}?{}", kept.join("&"));
    }
    Artifact {
        id,
        shown: s.to_owned(),
    }
}

/// Ticket keys (`ABC-123`), uppercased.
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

/// Artifacts in a word: pages (tracker pages become tickets), adjacent tickets (uppercase unless
/// `any_case`), or a schemeless address.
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
        // Markup opened before the scheme closes after the address.
        let opening: String = rest[..start]
            .chars()
            .rev()
            .take_while(|c| "*_~`".contains(*c))
            .collect();
        // The scan may stop inside the closing signs: take those the rest completes.
        // Sentence punctuation after them is not part of the address.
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

/// Address length after `://`: ends at a non-address char or unmatched bracket.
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

/// Strips sentence punctuation and wrapping markup.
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

/// Schemeless address: `www.` and host, or host with alphabetic TLD and path.
fn bare_page(word: &str) -> bool {
    let (host, path) = word.split_once('/').unwrap_or((word, ""));
    let top = host.rsplit_once('.').map_or("", |(_, top)| top);
    let named = top.chars().count() >= 2 && top.chars().all(char::is_alphabetic);
    named && (!path.is_empty() || fold(host).starts_with("www."))
}

/// Whole-name match: `a.txt` is not in `data.txt`.
fn named_in(text: &str, name: &str) -> bool {
    !name.is_empty()
        && text
            .match_indices(name)
            .any(|(at, _)| !text[..at].ends_with(word_char) && !text[at + name.len()..].starts_with(word_char))
}

/// Cheap prefilter: most words are not references.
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

/// Own, quoted and forwarded texts.
fn texts(m: &MessageView) -> impl Iterator<Item = &str> {
    std::iter::once(m.text.as_str()).chain(m.quote.iter().chain(&m.forwarded).map(|q| q.text.as_str()))
}

impl Artifact {
    /// Whether `m` mentions it or something close.
    pub fn is_in(&self, m: &MessageView) -> Points {
        let named = |name: &str| m.files.iter().any(|f| fold(f.trim()) == name);
        if self.id.strip_prefix("file:").is_some_and(named) {
            return Points::Exactly;
        }
        if self.id.starts_with("ticket:") {
            // Keys match in any case, but not inside a URL path.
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

    /// Search queries: for a page, its last path segment and the page.
    pub fn queries(&self) -> Vec<String> {
        let Some(page) = self.id.strip_prefix("url:") else {
            return vec![self.shown.clone()];
        };
        let path = page.split('?').next().unwrap_or_default();
        let last = path.split('/').skip(1).filter(|p| p.chars().count() > 2).last();
        last.map(str::to_owned).into_iter().chain([page.to_owned()]).collect()
    }
}

/// Unique artifacts of a message, max 50.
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
        let id = artifact("https://Wiki.ru/pay/api/").id;
        for s in [
            "HTTP://www.wiki.RU/pay/api",
            "wiki.ru/pay/api",
            "https://wiki.ru/pay/api?UTM_source=x#part",
        ] {
            assert_eq!(artifact(s).id, id, "{s}");
        }
        assert_ne!(artifact("https://wiki.ru/pay/api?page=2").id, id);
        assert_ne!(artifact("https://wiki.ru/Pay/API").id, id);
        assert_eq!(
            artifact("https://alice:Secret@Example.com/Doc").id,
            "url:example.com/Doc"
        );
        assert_eq!(
            artifact("https://example.com/Release?key=ABC").is_in(&of("https://example.com/release?key=abc")),
            Points::No
        );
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
            "url:wiki.ru/TEAM-2026/plan"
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
            is("https://wiki.ru/TEAM-2026/plan", &of("см. WIKI.ru/TEAM-2026/plan")),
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
