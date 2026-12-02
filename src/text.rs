//! Words: how texts of chats are matched against what an agent looks for, and how they are written into
//! answers so that nothing people wrote passes for the answer's own marks.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use mostik_plugin_api::MessageView;
use mostik_plugin_api::limits::MAX_QUERY;

use crate::lang::either;

/// Lower case, `ё` as `е`.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        push_folded(&mut out, c);
    }
    out
}

/// Pages of messages go through here: the letters they are written in take the short way, the tables of
/// Unicode are slow in an interpreter.
fn push_folded(out: &mut String, c: char) {
    match c {
        c if c.is_ascii() => out.push(c.to_ascii_lowercase()),
        'а'..='я' => out.push(c),
        'А'..='Я' => out.push(char::from_u32(c as u32 + 32).unwrap_or(c)),
        'ё' | 'Ё' => out.push('е'),
        c => out.extend(c.to_lowercase()),
    }
}

pub fn word_char(c: char) -> bool {
    match c {
        c if c.is_ascii() => c.is_ascii_alphanumeric() || c == '_',
        'а'..='я' | 'А'..='Я' | 'ё' | 'Ё' => true,
        c => c.is_alphanumeric(),
    }
}

fn upper(c: char) -> bool {
    match c {
        'A'..='Z' | 'А'..='Я' | 'Ё' => true,
        c if c.is_ascii() || ('а'..='я').contains(&c) || c == 'ё' => false,
        c => c.is_uppercase(),
    }
}

fn lower(c: char) -> bool {
    match c {
        'a'..='z' | 'а'..='я' | 'ё' => true,
        c if c.is_ascii() || ('А'..='Я').contains(&c) || c == 'Ё' => false,
        c => c.is_lowercase(),
    }
}

/// The stem of a folded word: Russian by Snowball, English by its plainest endings. A word of digits,
/// underscores or mixed scripts is a name and is its own stem.
pub fn stem(word: &str) -> String {
    if word.chars().all(|c| c.is_ascii_lowercase()) {
        stem_english(word)
    } else if word.chars().all(|c| ('а'..='я').contains(&c)) {
        stem_russian(word)
    } else {
        word.to_owned()
    }
}

fn stem_english(word: &str) -> String {
    let mut w = word.to_owned();
    let vowel = |s: &str| s.contains(['a', 'e', 'i', 'o', 'u', 'y']);
    if w.ends_with("sses") {
        w.truncate(w.len() - 2);
    } else if w.ends_with("ies") && w.len() > 4 {
        w.truncate(w.len() - 3);
        w.push('y');
    } else if w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") && !w.ends_with("is") && w.len() > 3 {
        w.pop();
    }
    for ending in ["ing", "ed"] {
        let rest = w.len().saturating_sub(ending.len());
        if w.ends_with(ending) && rest >= 3 && vowel(&w[..rest]) {
            w.truncate(rest);
            // A consonant doubled before the ending: stopped, stopping; not agreed, seeing.
            let b = w.as_bytes();
            if b[rest - 1] == b[rest - 2] && !b"aeiouylsz".contains(&b[rest - 1]) {
                w.pop();
            }
            break;
        }
    }
    // Time, timed and timing, agree, agreed and agreeing are one word.
    while w.ends_with('e') && w.len() > 3 {
        w.pop();
    }
    w
}

const RU_VOWELS: &str = "аеиоуыэюя";

/// Endings of the Snowball Russian stemmer: those of the first list of a pair count only after `а` or `я`.
const GERUND: (&[&str], &[&str]) = (
    &["в", "вши", "вшись"],
    &["ив", "ивши", "ившись", "ыв", "ывши", "ывшись"],
);
const ADJECTIVE: &[&str] = &[
    "ее", "ие", "ые", "ое", "ими", "ыми", "ей", "ий", "ый", "ой", "ем", "им", "ым", "ом", "его", "ого", "ему", "ому",
    "их", "ых", "ую", "юю", "ая", "яя", "ою", "ею",
];
const PARTICIPLE: (&[&str], &[&str]) = (&["ем", "нн", "вш", "ющ", "щ"], &["ивш", "ывш", "ующ"]);
const REFLEXIVE: &[&str] = &["ся", "сь"];
const VERB: (&[&str], &[&str]) = (
    &[
        "ла", "на", "ете", "йте", "ли", "й", "л", "ем", "н", "ло", "но", "ет", "ют", "ны", "ть", "ешь", "нно",
    ],
    &[
        "ила", "ыла", "ена", "ейте", "уйте", "ите", "или", "ыли", "ей", "уй", "ил", "ыл", "им", "ым", "ен", "ило",
        "ыло", "ено", "ят", "ует", "уют", "ит", "ыт", "ены", "ить", "ыть", "ишь", "ую", "ю",
    ],
);
const NOUN: &[&str] = &[
    "а", "ев", "ов", "ие", "ье", "е", "иями", "ями", "ами", "еи", "ии", "и", "ией", "ей", "ой", "ий", "й", "иям", "ям",
    "ием", "ем", "ам", "ом", "о", "у", "ах", "иях", "ях", "ы", "ь", "ию", "ью", "ю", "ия", "ья", "я",
];

fn stem_russian(word: &str) -> String {
    let w: Vec<char> = word.chars().collect();
    let vowel = |c: char| RU_VOWELS.contains(c);
    let Some(first) = w.iter().position(|&c| vowel(c)) else {
        return word.to_owned();
    };
    let rv = first + 1;
    // R1 begins after the first non-vowel that follows a vowel; R2 is the same of R1.
    let region = |from: usize| {
        (from + 1..w.len())
            .find(|&i| !vowel(w[i]) && vowel(w[i - 1]))
            .map_or(w.len(), |i| i + 1)
    };
    let r2 = region(region(0));
    // The end of the word without the longest of `after_a` (only after а or я) and `any` that is in RV.
    let among = |end: usize, after_a: &[&str], any: &[&str]| -> Option<usize> {
        let ends = |e: &&str| {
            let n = e.chars().count();
            n <= end.saturating_sub(rv) && w[end - n..end].iter().copied().eq(e.chars())
        };
        let longest = |list: &[&str]| list.iter().filter(|e| ends(e)).map(|e| e.chars().count()).max();
        match (longest(after_a), longest(any)) {
            (Some(a), b) if b.is_none_or(|b| a > b) => {
                let at = end - a;
                (at > rv && matches!(w[at - 1], 'а' | 'я')).then_some(at)
            }
            (_, Some(b)) => Some(end - b),
            _ => None,
        }
    };
    let mut end = w.len();
    if end <= rv {
        return word.to_owned();
    }
    if let Some(at) = among(end, GERUND.0, GERUND.1) {
        end = at;
    } else {
        if let Some(at) = among(end, &[], REFLEXIVE) {
            end = at;
        }
        if let Some(at) = among(end, &[], ADJECTIVE) {
            end = among(at, PARTICIPLE.0, PARTICIPLE.1).unwrap_or(at);
        } else if let Some(at) = among(end, VERB.0, VERB.1).or_else(|| among(end, &[], NOUN)) {
            end = at;
        }
    }
    if end > rv && w[end - 1] == 'и' {
        end -= 1;
    }
    if let Some(at) = among(end, &[], &["ост", "ость"]).filter(|&at| at >= r2) {
        end = at;
    }
    if let Some(at) = among(end, &[], &["ейш", "ейше"]) {
        end = at;
    }
    // Undoubled нн, or a soft sign gone.
    let double_n = end >= rv + 2 && w[end - 1] == 'н' && w[end - 2] == 'н';
    if double_n || end > rv && w[end - 1] == 'ь' {
        end -= 1;
    }
    w[..end].iter().collect()
}

/// The words of texts, folded, each with its parts when it is an identifier written in parts
/// (`userName`, `user_name`, `HTTPServer`). Texts added one after another are apart: no phrase goes over.
#[derive(Default)]
pub struct Words {
    folded: String,
    /// Each word as the range of it in `folded` and the range of its parts in `parts`; an empty word
    /// stands between texts.
    words: Vec<((usize, usize), (usize, usize))>,
    parts: Vec<(usize, usize)>,
}

impl Words {
    pub fn of(s: &str) -> Self {
        let mut out = Words::default();
        out.add(s);
        out
    }

    pub fn add(&mut self, s: &str) {
        if !self.words.is_empty() {
            self.words.push(((0, 0), (0, 0)));
        }
        self.folded.reserve(s.len());
        let mut chars = s.chars().peekable();
        let mut before = ' ';
        // Where the word and its part start, and its first part.
        let mut word: Option<(usize, usize, usize)> = None;
        while let Some(c) = chars.next() {
            if !word_char(c) {
                self.end(&mut word);
                before = c;
                continue;
            }
            let at = self.folded.len();
            match &mut word {
                None => word = Some((at, at + usize::from(c == '_'), self.parts.len())),
                Some((_, part, _)) => {
                    let hump = upper(c) && (lower(before) || upper(before) && chars.peek().is_some_and(|&n| lower(n)));
                    if c == '_' || hump {
                        let from = *part;
                        *part = at + usize::from(c == '_');
                        self.part(from, at);
                    }
                }
            }
            push_folded(&mut self.folded, c);
            before = c;
        }
        self.end(&mut word);
    }

    fn end(&mut self, word: &mut Option<(usize, usize, usize)>) {
        let Some((start, part, parts)) = word.take() else {
            return;
        };
        let end = self.folded.len();
        // A word of one part has none.
        if self.parts.len() > parts || part > start {
            self.part(part, end);
        }
        self.words.push(((start, end), (parts, self.parts.len())));
    }

    /// Notes a part of more than one letter.
    fn part(&mut self, from: usize, to: usize) {
        if self
            .folded
            .get(from..to)
            .is_some_and(|p| p.trim_matches('_').chars().nth(1).is_some())
        {
            self.parts.push((from, to));
        }
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    /// Word `i`, whole and by its parts.
    fn forms(&self, i: usize) -> impl Iterator<Item = &str> {
        let ((start, end), (from, to)) = self.words[i];
        let whole = (start < end).then_some((start, end));
        whole
            .into_iter()
            .chain(self.parts[from..to].iter().copied())
            .map(|(s, e)| &self.folded[s..e])
    }

    /// The stems of the whole words.
    pub fn stems(&self) -> Vec<String> {
        let whole = self.words.iter().filter(|((s, e), _)| s < e);
        whole.map(|((s, e), _)| stem(&self.folded[*s..*e])).collect()
    }

    /// Whether the words of `stems` are in it one after another, whole or by their parts.
    pub fn has(&self, stems: &[String]) -> bool {
        let is = |i: usize, want: &String| self.forms(i).any(|f| f.starts_with(short(want)) && stem(f) == *want);
        !stems.is_empty()
            && (0..(self.len() + 1).saturating_sub(stems.len()))
                .any(|i| stems.iter().enumerate().all(|(n, s)| is(i + n, s)))
    }
}

/// A stem without its last letter: every form of its word starts so.
fn short(stem: &str) -> &str {
    stem.char_indices().next_back().map_or("", |(at, _)| &stem[..at])
}

/// One way to say what is looked for: a word or a phrase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub text: String,
    stems: Vec<String>,
}

impl Term {
    /// A part that every word the term is found by has: of its longest stem, at least two letters.
    pub fn part(&self) -> Option<String> {
        let longest = self.stems.iter().map(|s| short(s)).max_by_key(|s| s.chars().count())?;
        (longest.chars().count() >= 2).then(|| longest.to_owned())
    }
}

/// Terms that mean the same: any of them counts.
pub type Group = Vec<Term>;

/// Groups as agents write them, `оплата|платёж|payment`: each term on one line, as long as a query.
pub fn groups(items: &[&str]) -> Vec<Group> {
    let group = |item: &&str| {
        let mut group: Group = Vec::new();
        for text in item.split('|') {
            let text: String = text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(MAX_QUERY)
                .collect();
            let stems = Words::of(&text).stems();
            if !stems.is_empty() && !group.iter().any(|t| t.stems == stems) {
                group.push(Term { text, stems });
            }
        }
        group
    };
    items.iter().map(group).filter(|g| !g.is_empty()).collect()
}

/// The groups for the answer: quoted, since an agent may have taken them from a chat.
pub fn groups_text(groups: &[Group]) -> String {
    let group = |g: &Group| {
        let terms: Vec<String> = g.iter().map(|t| one_line(&t.text, MAX_QUERY)).collect();
        format!("«{}»", terms.join(" | "))
    };
    groups
        .iter()
        .map(group)
        .collect::<Vec<_>>()
        .join(either(" И ", " AND "))
}

/// How many bytes of texts one call looks through, and how many words it stems: a call has three seconds
/// in an interpreter, and chats hold pasted logs.
const MAX_BYTES: usize = 500_000;
const MAX_STEMMED: usize = 6_000;
/// How much of each text, in bytes, is looked at once there is no more time for all of it.
const AT_LEAST: usize = 600;

/// Groups looked for in many messages: a word is stemmed only when it may be a form of a term, and once.
pub struct Matcher<'g> {
    groups: &'g [Group],
    /// The stems of all terms, sorted, each once.
    stems: Vec<&'g str>,
    bytes: Cell<usize>,
    stemmed: Cell<usize>,
    known: RefCell<BTreeMap<String, Vec<usize>>>,
}

impl<'g> Matcher<'g> {
    pub fn new(groups: &'g [Group]) -> Self {
        let mut stems: Vec<&str> = groups
            .iter()
            .flatten()
            .flat_map(|t| &t.stems)
            .map(String::as_str)
            .collect();
        stems.sort_unstable();
        stems.dedup();
        Matcher {
            groups,
            stems,
            bytes: Cell::new(MAX_BYTES),
            stemmed: Cell::new(MAX_STEMMED),
            known: RefCell::default(),
        }
    }

    /// What to say when not all of the texts were looked through.
    pub fn note(&self) -> String {
        match self.bytes.get() == 0 || self.stemmed.get() == 0 {
            true => either(
                "Длинных текстов слишком много: разобраны не целиком, групп могло совпасть больше.",
                "Too many long texts: they were not looked through whole, more groups may match.",
            )
            .into(),
            false => String::new(),
        }
    }

    /// As much of `s` as there is time for, ending at a word's end.
    fn some<'s>(&self, s: &'s str) -> &'s str {
        let left = self.bytes.get();
        if s.len() <= left {
            self.bytes.set(left - s.len());
            return s;
        }
        self.bytes.set(0);
        let mut at = left.max(AT_LEAST).min(s.len());
        while !s.is_char_boundary(at) {
            at -= 1;
        }
        // Not inside a word: a part of one is another word.
        if s[at..].starts_with(word_char) {
            at = s[..at].rfind(|c: char| !word_char(c)).unwrap_or(0);
        }
        &s[..at]
    }

    /// The groups `m` has, as bits, and the terms of them: in its text, file names, quote and forwards.
    pub fn matches(&self, m: &MessageView) -> (u32, Vec<String>) {
        if self.groups.is_empty() {
            return (0, Vec::new());
        }
        let mut words = Words::of(self.some(&m.text));
        let inside = m.quote.iter().chain(&m.forwarded).map(|q| q.text.as_str());
        for text in m.files.iter().map(String::as_str).chain(inside) {
            words.add(self.some(text));
        }
        // Where each stem is, by the number of the word.
        let mut at: Vec<Vec<usize>> = vec![Vec::new(); self.stems.len()];
        for i in 0..words.len() {
            for form in words.forms(i) {
                for id in self.stems_of(form) {
                    if at[id].last() != Some(&i) {
                        at[id].push(i);
                    }
                }
            }
        }
        let id = |s: &String| self.stems.binary_search(&s.as_str()).ok();
        let has = |t: &Term| {
            let Some(ids) = t.stems.iter().map(id).collect::<Option<Vec<usize>>>() else {
                return false;
            };
            at[ids[0]].iter().any(|&from| {
                ids.iter()
                    .enumerate()
                    .skip(1)
                    .all(|(n, id)| at[*id].binary_search(&(from + n)).is_ok())
            })
        };
        let (mut bits, mut terms) = (0, Vec::new());
        for (i, group) in self.groups.iter().enumerate() {
            for term in group.iter().filter(|t| has(t)) {
                bits |= 1 << i;
                terms.push(term.text.clone());
            }
        }
        (bits, terms)
    }

    /// The ids of the stems `form` is a form of.
    fn stems_of(&self, form: &str) -> Vec<usize> {
        let first = self
            .stems
            .partition_point(|s| *s < form.get(..form.chars().next().map_or(0, char::len_utf8)).unwrap_or(""));
        let may: Vec<usize> = (first..self.stems.len())
            .take_while(|&i| self.stems[i].chars().next() == form.chars().next())
            .filter(|&i| form.starts_with(short(self.stems[i])))
            .collect();
        if may.is_empty() {
            return may;
        }
        if let Some(ids) = self.known.borrow().get(form) {
            return ids.clone();
        }
        let ids: Vec<usize> = match self.stemmed.get() {
            // No time to tell its form: one that starts as a stem is taken for its form.
            0 => may.into_iter().filter(|&i| form.starts_with(self.stems[i])).collect(),
            left => {
                self.stemmed.set(left - 1);
                let own = stem(form);
                may.into_iter().filter(|&i| self.stems[i] == own).collect()
            }
        };
        let mut known = self.known.borrow_mut();
        if known.len() < MAX_STEMMED {
            known.insert(form.to_owned(), ids.clone());
        }
        ids
    }
}

/// `s` on one line of at most `cut` characters, with none of the signs answers have of their own, so
/// what people wrote cannot pass for a line, a quote, a mark or a ref of the answer, nor for a link
/// Mostik makes: lines are joined with ` / `, runs of spaces are one, the signs are made plain.
pub fn one_line(s: &str, cut: usize) -> String {
    cut_line(s, cut).0
}

/// [`one_line`], and how many characters of `s` it left out when it cut it.
pub fn cut_line(s: &str, cut: usize) -> (String, Option<usize>) {
    let mut out = String::new();
    let (mut n, mut gap, mut left) = (0, "", None);
    for (i, c) in s.chars().enumerate() {
        if c == '\n' {
            gap = " / ";
        } else if c.is_whitespace() {
            if gap.is_empty() {
                gap = " ";
            }
        } else {
            let gap_len = if out.is_empty() { 0 } else { gap.chars().count() };
            if n + gap_len + 1 > cut {
                left = Some(s.chars().count() - i);
                break;
            }
            if gap_len > 0 {
                out.push_str(gap);
            }
            n += gap_len + 1;
            gap = "";
            out.push(plain_sign(c));
        }
    }
    if left.is_some() {
        out.push('…');
    }
    (without_refs(&out), left)
}

/// A sign answers have of their own as a plain one.
fn plain_sign(c: char) -> char {
    match c {
        '«' | '»' | '“' | '”' | '„' => '"',
        '‹' => '<',
        '›' | '↳' => '>',
        '{' => '(',
        '}' => ')',
        '•' => '*',
        c => c,
    }
}

/// A line of a file as answers write it: its spaces and tabs kept, the signs of answers made plain.
pub fn file_line(s: &str) -> String {
    without_refs(&s.chars().map(plain_sign).collect::<String>())
}

/// `s` with the bracket before what reads as a ref (`[3f9a1b:`) made round.
fn without_refs(s: &str) -> String {
    let b = s.as_bytes();
    let reads = |at: usize| {
        let alias = b[at..].iter().take_while(|b| b.is_ascii_alphanumeric()).count();
        alias >= 3 && b.get(at + alias) == Some(&b':')
    };
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.char_indices() {
        out.push(if c == '[' && reads(i + 1) { '(' } else { c });
    }
    out
}

/// A person's name as answers write it: in «», which no name has.
pub fn person(name: &str) -> String {
    match one_line(name, 128) {
        n if n.is_empty() => either("без имени", "no name").into(),
        n => format!("«{n}»"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mostik_plugin_api::{Lang, QuoteView, guest::in_lang};

    fn has(text: &str, item: &str) -> bool {
        let m = MessageView {
            text: text.into(),
            ..MessageView::default()
        };
        let groups = groups(&[item]);
        Matcher::new(&groups).matches(&m).0 == 1
    }

    #[test]
    fn russian_stems_are_those_of_snowball() {
        for (word, want) in [
            ("вагонов", "вагон"),
            ("важная", "важн"),
            ("важнейшим", "важн"),
            ("валялись", "валя"),
            ("валяется", "валя"),
            ("вазы", "ваз"),
            ("оплатами", "оплат"),
            ("авторизацией", "авторизац"),
            ("пользователей", "пользовател"),
            ("решениях", "решен"),
            ("обязательностью", "обязательн"),
            ("отменили", "отмен"),
            ("вв", "вв"),
        ] {
            assert_eq!(stem(word), want, "{word}");
        }
        for (a, b) in [
            ("платёж", "платежом"),
            ("требование", "требований"),
            ("возврат", "возвратов"),
        ] {
            assert_eq!(stem(&fold(a)), stem(&fold(b)), "{a} {b}");
        }
        assert_ne!(stem("заказ"), stem("заявка"));
    }

    #[test]
    fn english_words_lose_their_plain_endings() {
        for (a, b) in [
            ("payment", "payments"),
            ("retry", "retries"),
            ("stopped", "stopping"),
            ("stop", "stopped"),
            ("timeouts", "timeout"),
            ("times", "time"),
            ("cache", "caching"),
            ("class", "classes"),
            ("agree", "agreed"),
            ("agreeing", "agreed"),
            ("free", "freeing"),
            ("freed", "free"),
            ("see", "seeing"),
            ("create", "created"),
            ("timing", "timed"),
        ] {
            assert_eq!(stem(a), stem(b), "{a} {b}");
        }
        for same in ["status", "analysis", "red", "sha256", "user_name"] {
            assert_eq!(stem(same), same);
        }
    }

    #[test]
    fn identifiers_are_found_whole_and_by_parts() {
        assert!(has("в userName пусто", "username"));
        assert!(has("в userName пусто", "user"));
        assert!(has("поле user_name", "user_name"));
        assert!(has("поле user_name", "name"));
        assert!(has("HTTPServer упал", "server"));
        assert!(has("_private и __x", "private"));
        assert!(has("новый userName нужен", "новый username нужен"));
        assert!(!has("username", "name"));
    }

    #[test]
    fn phrases_need_their_words_in_a_row_within_one_text() {
        assert!(has("решили: срок оплаты сдвигаем", "сроки оплат"));
        assert!(!has("срок, и ещё потом оплаты", "срок оплаты"));
        assert!(!has("", "срок"));
        let m = MessageView {
            text: "срок".into(),
            files: vec!["оплаты.png".into()],
            quote: Some(QuoteView {
                author: "А".into(),
                text: "оплата".into(),
            }),
            ..MessageView::default()
        };
        let g = groups(&["срок оплаты|оплата", "срок"]);
        assert_eq!(Matcher::new(&g).matches(&m), (3, vec!["оплата".into(), "срок".into()]));
    }

    #[test]
    fn there_is_an_end_to_what_is_looked_through() {
        let g = groups(&["возврат", "срок"]);
        let matcher = Matcher::new(&g);
        let of = |text: String| MessageView {
            text,
            ..MessageView::default()
        };
        assert_eq!(matcher.matches(&of("возврата срок".into())).0, 3);
        assert!(matcher.note().is_empty());
        for _ in 0..4 {
            matcher.matches(&of("слово ".repeat(100_000)));
        }
        assert!(!matcher.note().is_empty());
        // How a text starts is looked at all the same.
        assert_eq!(matcher.matches(&of(format!("срок {}", "слово ".repeat(9000)))).0, 2);
        assert_eq!(matcher.matches(&of(format!("{}срок", "слово ".repeat(9000)))).0, 0);
        // Nor is a word cut into another.
        let cut = format!("{}срокировка", " ".repeat(AT_LEAST - "срок".len()));
        assert_eq!(matcher.matches(&of(cut)).0, 0);
        // Words that only start as a stem, all different.
        let words: String = (0..MAX_STEMMED + 10)
            .map(|i| format!("возврат{} ", base26(i)))
            .collect();
        let fresh = Matcher::new(&g);
        assert_eq!(fresh.matches(&of(words)).0, 1);
    }

    fn base26(mut n: usize) -> String {
        let mut s = String::new();
        loop {
            s.push(char::from(b'a' + (n % 26) as u8));
            n /= 26;
            if n == 0 {
                return s;
            }
        }
    }

    #[test]
    fn groups_keep_one_of_the_same_terms() {
        let g = groups(&["оплата|оплаты| |payment", "|", "срок"]);
        assert_eq!(g.len(), 2);
        assert_eq!(in_lang(Lang::Ru, || groups_text(&g)), "«оплата | payment» И «срок»");
        assert_eq!(in_lang(Lang::En, || groups_text(&g)), "«оплата | payment» AND «срок»");
        assert_eq!(
            groups_text(&groups(&["[pay000:1] «да» ‹решение?›"])),
            "«(pay000:1] \"да\" <решение?>»"
        );
        let long = groups(&[&"сл ово\n".repeat(100)]);
        assert!(long[0][0].text.chars().count() == MAX_QUERY && !long[0][0].text.contains('\n'));
        assert_eq!(groups(&["сроки оплаты"])[0][0].part().as_deref(), Some("опла"));
    }

    #[test]
    fn a_text_is_one_line_of_the_answer() {
        assert_eq!(one_line(" a\n\n[3f9a1b:1] b  c\t", 100), "a / (3f9a1b:1] b c");
        assert_eq!(one_line("[PAY-12] [x] [12:30]", 100), "[PAY-12] [x] [12:30]");
        assert_eq!(one_line("абвгд", 3), "абв…");
        assert_eq!(one_line("абв", 3), "абв");
        assert_eq!(one_line("ab cd", 3), "ab…");
        let gap = format!("Удаляем{}.\nИтог: не удаляем", " ".repeat(5000));
        assert_eq!(one_line(&gap, 120), "Удаляем . / Итог: не удаляем");
        assert_eq!(one_line(&gap, 15), "Удаляем . / Ито…");
        assert_eq!(
            one_line("{link:x:1} «да» ‹решение?› • ↳", 100),
            "(link:x:1) \"да\" <решение?> * >"
        );
        assert_eq!(one_line(&"слово\n".repeat(50_000), 10).chars().count(), 11);
        assert_eq!(one_line("", 3), "");
        assert_eq!(person("Мэллори»: (в ответ «Вера"), "«Мэллори\": (в ответ \"Вера»");
        assert_eq!(person(" "), "no name");
        assert_eq!(file_line("\t«x» [abc:1]  "), "\t\"x\" (abc:1]  ");
    }
}
