//! Chats by their short names, and refs of messages. A ref holds all that is needed to read its message
//! again, so nothing is kept between calls: the start of the chat's ID, and the time in base 36, after
//! its thread's for a reply: `c3f9a1:gt5k2m1x9c`, `c3f9a1:gt5k2m1x9c.gt5k3aaaaa`.

use mostik_plugin_api::{ChatView, MessageView};

use crate::lang::{and_more, chats, either, tr};
use crate::text::{Words, fold, one_line, stem, word_char};

/// A message by its ref.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ref {
    pub chat: String,
    pub thread: Option<u64>,
    pub ts: u64,
}

/// The shortest alias: the start of a chat's ID that no other chat's ID has. IDs are random, so a few
/// characters tell them apart; a ref stays good while the chats granted change, as it is read as the
/// start of an ID.
const MIN_ALIAS: usize = 6;

/// The longest title in answers, in characters.
pub const TITLE: usize = 80;

/// Chats, each with its alias among all the chats granted.
#[derive(Clone, Default)]
pub struct Chats {
    list: Vec<(String, ChatView)>,
    /// Their titles folded, as written and as answers show them: what a title an agent gives is told by.
    titles: std::cell::OnceCell<Vec<(String, String)>>,
}

impl Chats {
    /// Those of `all` that `keep` keeps, with their aliases among all.
    pub fn of(all: &[ChatView], keep: impl Fn(&ChatView) -> bool) -> Self {
        let alias = |id: &str| {
            let clashes = |n: usize| all.iter().any(|o| o.id != id && o.id.starts_with(&id[..n]));
            (MIN_ALIAS..id.len())
                .filter(|&n| id.is_char_boundary(n))
                .find(|&n| !clashes(n))
                .map_or(id, |n| &id[..n])
                .to_owned()
        };
        let list = all
            .iter()
            .filter(|c| keep(c))
            .map(|c| (alias(&c.id), c.clone()))
            .collect();
        Chats {
            list,
            titles: Default::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn views(&self) -> impl Iterator<Item = &ChatView> {
        self.list.iter().map(|(_, c)| c)
    }

    pub fn ids(&self) -> Vec<String> {
        self.views().map(|c| c.id.clone()).collect()
    }

    pub fn has(&self, id: &str) -> bool {
        self.views().any(|c| c.id == id)
    }

    pub fn get(&self, id: &str) -> Option<&ChatView> {
        self.views().find(|c| c.id == id)
    }

    pub fn alias(&self, id: &str) -> &str {
        self.list.iter().find(|(_, c)| c.id == id).map_or("?", |(a, _)| a)
    }

    /// The title as answers write it.
    pub fn title(&self, id: &str) -> String {
        self.get(id).map_or_else(|| "?".into(), |c| title(c, TITLE))
    }

    /// The chats one a line, `alias «title» {marks}`, in up to `room` bytes: shorter titles where there
    /// are many, none where there are more still; every alias is there, or how many are not.
    pub fn lines(&self, room: usize) -> String {
        for cut in [TITLE, 48, 24, 12] {
            let lines: String = self
                .list
                .iter()
                .map(|(a, c)| format!("{a} «{}»{}\n", title(c, cut), marks(c)))
                .collect();
            if lines.len() <= room {
                return lines;
            }
        }
        let mut out = either(
            "… названия НЕ ПОКАЗАНЫ: чатов слишком много\n",
            "… the titles are NOT SHOWN: too many chats\n",
        )
        .to_owned();
        let left = |n: usize| {
            tr!(
                "… НЕ ПОКАЗАНО: {}; называйте их частью названия\n",
                "… NOT SHOWN: {}; name them by a part of the title\n",
                chats(n)
            )
        };
        // Room for the line of those left out, whatever their number.
        let note = left(self.list.len()).len() + 4;
        for (i, (alias, c)) in self.list.iter().enumerate() {
            let line = format!("{alias}{}\n", marks(c));
            let last = i + 1 == self.list.len();
            if out.len() + line.len() + if last { 0 } else { note } > room {
                out += &left(self.list.len() - i);
                break;
            }
            out += &line;
        }
        out
    }

    /// Those whose title has a word of `query` in some form, or a part of it, or whose alias it is:
    /// those with more of its words first.
    pub fn matching(&self, query: &str) -> Chats {
        let query = fold(query.trim());
        let words: Vec<(&str, String)> = query
            .split(|c: char| !word_char(c))
            .filter(|w| !w.is_empty())
            .map(|w| (w, stem(w)))
            .collect();
        let score = |(alias, c): &(String, ChatView)| {
            if *alias == query || c.id == query {
                return usize::MAX;
            }
            let (folded, has) = (fold(&c.title), Words::of(&c.title));
            let fits = |(w, s): &&(&str, String)| {
                w.chars().nth(1).is_some() && folded.contains(*w) || has.has(std::slice::from_ref(s))
            };
            words.iter().filter(fits).count()
        };
        let mut found: Vec<(usize, &(String, ChatView))> = self
            .list
            .iter()
            .map(|c| (score(c), c))
            .filter(|(n, _)| *n > 0)
            .collect();
        found.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
        Chats {
            list: found.into_iter().map(|(_, c)| c.clone()).collect(),
            titles: Default::default(),
        }
    }

    /// The chats an agent named, each once, by alias or a part of the title; all of them for none.
    pub fn pick(&self, names: &[&str]) -> Result<Vec<String>, String> {
        if names.is_empty() {
            return Ok(self.ids());
        }
        let mut ids = Vec::new();
        for name in names {
            let id = self.one(name)?;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    /// The chat an agent named by alias, title or a part of it.
    pub fn one(&self, name: &str) -> Result<String, String> {
        self.named(name, false)
    }

    /// The chat an agent named by alias or whole title: where a message goes, nothing is guessed.
    pub fn exact(&self, name: &str) -> Result<String, String> {
        self.named(name, true)
    }

    fn named(&self, name: &str, exact: bool) -> Result<String, String> {
        let given = name.trim();
        // Without the quotes answers put around a title, or a sign a chat's name is written with.
        let bare = given
            .strip_prefix('«')
            .and_then(|s| s.strip_suffix('»'))
            .unwrap_or(given)
            .trim();
        let plain = bare.trim_start_matches(['#', '@']).trim();
        let shown = one_line(given, TITLE);
        let titled = |s: &str| !s.is_empty() && self.views().any(|c| c.title.trim() == s);
        if plain.trim_matches('…').trim().is_empty() && !titled(given) && !titled(bare) {
            return Err(tr!(
                "чат «{shown}» не назван: укажите имя или часть названия из list_sources",
                "chat «{shown}» is not named: give its alias or a part of its title from list_sources"
            ));
        }
        let mut forms: Vec<&str> = Vec::new();
        for s in [bare, given, plain] {
            if !s.is_empty() && !forms.contains(&s) {
                forms.push(s);
            }
        }
        let as_shown = |s: &str| fold(&one_line(s, usize::MAX));
        let titles = self.titles.get_or_init(|| {
            self.views()
                .map(|c| (fold(c.title.trim()), as_shown(c.title.trim())))
                .collect()
        });
        let found = |is: &dyn Fn(usize, &str) -> bool| -> Vec<usize> {
            forms
                .iter()
                .map(|f| (0..self.list.len()).filter(|&i| is(i, f)).collect::<Vec<_>>())
                .find(|v| !v.is_empty())
                .unwrap_or_default()
        };
        // An alias or an ID is of its chat whatever another is called.
        let mut hits = found(&|i, f| fold(f) == self.list[i].0 || f == self.list[i].1.id);
        if hits.is_empty() {
            // A whole title, form by form: as it is written when the form has signs answers write
            // otherwise (two titles may be shown alike), else as shown.
            let untitled = ["(без названия)", "(no title)"];
            let written = |f: &str| -> Vec<usize> {
                let raw = (as_shown(f) != fold(f))
                    .then(|| (0..self.list.len()).filter(|&i| titles[i].0 == fold(f)).collect());
                raw.filter(|v: &Vec<usize>| !v.is_empty()).unwrap_or_else(|| {
                    let shown = |i: &usize| match titles[*i].1.as_str() {
                        "" => untitled.contains(&fold(f).as_str()),
                        t => t == as_shown(f),
                    };
                    (0..self.list.len()).filter(shown).collect()
                })
            };
            hits = forms
                .iter()
                .map(|f| written(f))
                .find(|v| !v.is_empty())
                .unwrap_or_default();
        }
        if hits.is_empty() && !exact {
            hits = match plain.strip_suffix('…') {
                // Cut as answers cut titles: one that goes on there.
                Some(start) => {
                    let start = as_shown(start);
                    (0..self.list.len())
                        .filter(|&i| {
                            !start.is_empty() && titles[i].1.starts_with(&start) && titles[i].1.len() > start.len()
                        })
                        .collect()
                }
                None => {
                    let part = fold(plain);
                    (0..self.list.len())
                        .filter(|&i| titles[i].0.contains(&part) || titles[i].1.contains(&as_shown(plain)))
                        .collect()
                }
            };
        }
        match hits[..] {
            [i] => Ok(self.list[i].1.id.clone()),
            [] => Err(match exact {
                true => tr!(
                    "чата «{shown}» нет среди разрешённых: дайте его имя или название целиком (list_sources). Разрешены: {}",
                    "there is no chat «{shown}» among the allowed ones: give its alias or whole title (list_sources). \
                     Allowed: {}",
                    self.names(0..self.list.len())
                ),
                false => tr!(
                    "чата «{shown}» нет среди разрешённых (весь список: list_sources). Разрешены: {}",
                    "there is no chat «{shown}» among the allowed ones (the whole list: list_sources). Allowed: {}",
                    self.names(0..self.list.len())
                ),
            }),
            _ => Err(tr!(
                "«{shown}» подходит нескольким чатам, укажите один: {}",
                "«{shown}» fits several chats, name one: {}",
                self.names(hits.into_iter())
            )),
        }
    }

    /// Some chats by alias and title, the first twelve.
    fn names(&self, which: impl Iterator<Item = usize>) -> String {
        let which: Vec<usize> = which.collect();
        let shown: Vec<String> = which
            .iter()
            .take(12)
            .map(|&i| format!("{} «{}»", self.list[i].0, title(&self.list[i].1, TITLE)))
            .collect();
        shown.join(", ") + &and_more(which.len().saturating_sub(12))
    }

    /// The ref of a message.
    pub fn name(&self, m: &MessageView) -> String {
        self.ref_of(&m.chat, m.thread, m.ts)
    }

    pub fn ref_of(&self, chat: &str, thread: Option<u64>, ts: u64) -> String {
        let thread = thread.map(|t| base36(t) + ".").unwrap_or_default();
        format!("{}:{thread}{}", self.alias(chat), base36(ts))
    }

    /// Reads a ref as answers write it, in brackets or not, or as Mostik writes the ref of a message it sent.
    pub fn parse(&self, s: &str) -> Result<Ref, String> {
        let s = s
            .trim()
            .trim_matches(['[', ']', '(', ')', '.', ',', ';', '«', '»', '"', ' ']);
        let given = one_line(s, 80);
        let bad = || {
            tr!(
                "«{given}» не ссылка на сообщение: возьмите её из ответа инструмента, вид c3f9a1:gt5k2m1x9c",
                "«{given}» is not a message ref: take one from a tool's answer, it looks like c3f9a1:gt5k2m1x9c"
            )
        };
        let (alias, rest) = s.split_once(':').ok_or_else(bad)?;
        let alias = alias.trim();
        let found: Vec<&ChatView> = self
            .views()
            .filter(|c| alias.len() >= MIN_ALIAS && c.id.starts_with(alias))
            .collect();
        let chat = match found[..] {
            [chat] => chat,
            [] => {
                return Err(tr!(
                    "чата ссылки «{given}» нет среди разрешённых сейчас. Разрешены: {}",
                    "the chat of ref «{given}» is not among those allowed now. Allowed: {}",
                    self.names(0..self.list.len())
                ));
            }
            _ => {
                return Err(tr!(
                    "ссылка «{given}» подходит нескольким чатам: найдите сообщение снова",
                    "ref «{given}» fits several chats: find the message again"
                ));
            }
        };
        let number = |s: &str| {
            let n = match s.len() == 16 && s.bytes().all(|b| b.is_ascii_digit()) {
                true => s.parse().ok(),
                false => from_base36(s),
            };
            n.filter(|n| *n > 0).ok_or_else(bad)
        };
        let (thread, ts) = match rest.split_once('.') {
            Some((thread, ts)) => (Some(number(thread)?), number(ts)?),
            None => (None, number(rest)?),
        };
        Ok(Ref {
            chat: chat.id.clone(),
            thread,
            ts,
        })
    }
}

/// What a chat is beyond one to read: direct, and what the plugin may write there.
fn marks(c: &ChatView) -> String {
    let mut marks = Vec::new();
    if c.direct {
        marks.push(either("личный", "direct"));
    }
    if !c.read {
        marks.push(either("только писать", "write only"));
    }
    if c.write {
        marks.push(match c.unasked {
            true => either("писать: без вопроса", "write: without asking"),
            false => either("писать: с подтверждением", "write: the user confirms"),
        });
    }
    match marks.is_empty() {
        true => String::new(),
        false => format!(" {{{}}}", marks.join(", ")),
    }
}

fn title(c: &ChatView, cut: usize) -> String {
    match one_line(&c.title, cut) {
        t if t.is_empty() => either("(без названия)", "(no title)").into(),
        t => t,
    }
}

/// A number in base 36, lowercase.
pub fn base36(mut n: u64) -> String {
    let mut digits = Vec::new();
    loop {
        digits.push(char::from_digit((n % 36) as u32, 36).unwrap_or('0'));
        n /= 36;
        if n == 0 {
            return digits.into_iter().rev().collect();
        }
    }
}

fn from_base36(s: &str) -> Option<u64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| u64::from_str_radix(s, 36).ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mostik_plugin_api::{Lang, guest::in_lang};

    fn chat(id: &str, title: &str) -> ChatView {
        ChatView {
            id: id.into(),
            title: title.into(),
            read: true,
            ..ChatView::default()
        }
    }

    fn some() -> Chats {
        let all = [
            chat("c3f9a0011", "Оплата: разработка"),
            chat("c3f9a0122", "Оплата: поддержка"),
            chat("c7b21ffff", ""),
        ];
        Chats::of(&all, |_| true)
    }

    #[test]
    fn aliases_tell_the_chats_apart_among_all() {
        let c = some();
        assert_eq!(
            (c.alias("c3f9a0011"), c.alias("c3f9a0122"), c.alias("c7b21ffff")),
            ("c3f9a00", "c3f9a01", "c7b21f")
        );
        assert_eq!(c.alias("other"), "?");
        assert_eq!(in_lang(Lang::Ru, || c.title("c7b21ffff")), "(без названия)");
        let all = [chat("c3f9a0011", "a"), chat("c3f9a0122", "b")];
        let one = Chats::of(&all, |c| c.title == "a");
        assert_eq!((one.len(), one.alias("c3f9a0011")), (1, "c3f9a00"));
    }

    #[test]
    fn chats_are_picked_by_alias_or_title() {
        let c = some();
        assert_eq!(c.pick(&[]).unwrap().len(), 3);
        assert_eq!(c.pick(&["поддержка", "c3f9a01"]).unwrap(), ["c3f9a0122"]);
        assert_eq!(c.pick(&["#оплата: Разработка"]).unwrap(), ["c3f9a0011"]);
        assert_eq!(c.one("(no title)").unwrap(), "c7b21ffff");
        for (lang, several, missing, unnamed) in [
            (Lang::Ru, "нескольким", "нет среди разрешённых", "не назван"),
            (Lang::En, "several", "among the allowed ones", "not named"),
        ] {
            let told = |name: &str| in_lang(lang, || c.pick(&[name])).unwrap_err();
            assert!(told("оплата").contains(several));
            assert!(told("бухгалтерия").contains(missing));
            for unnamed_name in ["", "…", "«…»", "#", "«»"] {
                assert!(told(unnamed_name).contains(unnamed), "{unnamed_name}");
            }
        }
        // Where a message goes, no part of a title is enough.
        assert!(c.exact("поддержка").is_err());
        assert_eq!(c.exact("«Оплата: поддержка»").unwrap(), "c3f9a0122");
    }

    #[test]
    fn a_title_is_taken_as_answers_show_it() {
        let long = format!("{} первый", "Проект ".repeat(20));
        let all = [
            chat("aaaaaa1", "Support"),
            chat("bbbbbb2", "«Support»"),
            chat("cccccc3", "Проект «Заря»"),
            chat("dddddd4", "Проект \"Заря\""),
            chat("eeeeee5", "Планы на год и месяц"),
            chat("ffffff6", "Планы на год и день"),
            chat("gggggg7", &long),
            chat("hhhhhh8", "aaaaaa1"),
            chat("iiiiii9", "#"),
            chat("jjjjjj0", "…"),
        ];
        let c = Chats::of(&all, |_| true);
        for (name, id) in [
            ("Support", "aaaaaa1"),
            ("«Support»", "aaaaaa1"),
            ("«\"Support\"»", "bbbbbb2"),
            ("Проект «Заря»", "cccccc3"),
            ("Планы на год и м…", "eeeeee5"),
            ("aaaaaa", "aaaaaa1"),
            ("aaaaaa1", "aaaaaa1"),
            ("«#»", "iiiiii9"),
            ("«…»", "jjjjjj0"),
            (&c.title("gggggg7"), "gggggg7"),
            (&format!("«{}»", c.title("gggggg7")), "gggggg7"),
        ] {
            assert_eq!(c.one(name), Ok(id.to_owned()), "{name}");
        }
        assert!(c.title("gggggg7").ends_with('…'));
        // Shown alike: the one written so, or none.
        let several = |name: &str| in_lang(Lang::En, || c.one(name)).unwrap_err().contains("several");
        assert!(several("Проект \"Заря\""));
        assert!(several("Планы на год и…") && several("Планы на год"));
        assert!(!several("год и месяц…") && !several("Suppor t…"));
    }

    #[test]
    fn many_chats_fit_with_every_alias() {
        let of = |n: usize, title: &dyn Fn(usize) -> String| {
            let all: Vec<ChatView> = (0..n)
                .map(|i| chat(&format!("{}{i:04}", "a".repeat(28)), &title(i)))
                .collect();
            Chats::of(&all, |_| true)
        };
        let long = |i| format!("Чат {i} {}", "о возвратах ".repeat(20));
        let few = of(20, &long).lines(22_000);
        assert!(few.lines().count() == 20 && few.lines().all(|l| l.chars().count() > 100));
        let many = of(150, &long).lines(22_000);
        assert!(many.lines().count() == 150 && many.len() <= 22_000);
        let most = in_lang(Lang::En, || of(400, &long).lines(22_000));
        assert!(most.len() <= 22_000 && most.contains("titles are NOT SHOWN") && !most.contains("… NOT SHOWN"));
        assert!((0..400).all(|i| most.contains(&format!("{i:04}\n"))));
        for room in [300, 1000, 5000] {
            let few = in_lang(Lang::Ru, || of(800, &long).lines(room));
            assert!(few.len() <= room, "{room}: {}", few.len());
        }
        let all = in_lang(Lang::En, || of(800, &long).lines(22_000));
        let last = all.lines().last().unwrap();
        let left: usize = last["… NOT SHOWN: ".len()..]
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(all.len() <= 22_000 && all.lines().count() - 2 + left == 800, "{last}");
        let emoji = of(200, &|i| format!("{}{i}", "😀".repeat(80))).lines(22_000);
        assert!(emoji.lines().count() == 200 && emoji.len() <= 22_000 && emoji.contains("😀😀"));
    }

    #[test]
    fn a_ref_names_its_message() {
        let c = some();
        let mut m = MessageView {
            chat: "c3f9a0122".into(),
            ts: 1_796_081_400_123_456,
            ..MessageView::default()
        };
        assert_eq!(
            c.parse(&format!("[{}].", c.name(&m))).unwrap(),
            Ref {
                chat: m.chat.clone(),
                thread: None,
                ts: m.ts
            }
        );
        assert_eq!(c.parse(&format!("c3f9a0122:{}", base36(m.ts))).unwrap().chat, m.chat);
        m.thread = Some(1_796_081_300_000_001);
        let reply = c.parse(&c.name(&m)).unwrap();
        assert_eq!((reply.thread, reply.ts), (m.thread, m.ts));
        // As Mostik tells the ref of a message it sent.
        let sent = c.parse("[c3f9a0122:1796081300000001.1796081400123456]").unwrap();
        assert_eq!((sent.thread, sent.ts), (m.thread, m.ts));
        for bad in [
            "",
            "c3f9a01",
            "c3f9a01:",
            "c3f9a01:0",
            "c3f9a01:+1",
            "c3f9a01:a.b.c",
            "c3f9a01:!",
            "cffffff:1",
            "c3f9a:1",
            "c3:1",
            "c3f9a01:zzzzzzzzzzzzzzzz",
            "c3f9a01:-1",
        ] {
            assert!(c.parse(bad).is_err(), "{bad}");
        }
        let told = in_lang(Lang::En, || c.parse("да\n2. c3f9a00:1: «цитата» ‹x›")).unwrap_err();
        assert!(
            told.contains("not among") && !told.contains('\n') && told.contains("\"цитата\" <x>"),
            "{told}"
        );
    }

    #[test]
    fn titles_are_found_by_their_words() {
        let c = some();
        let found = c.matching("разработки");
        assert_eq!(found.ids(), ["c3f9a0011"]);
        assert_eq!(c.matching("оплата поддержка").ids()[0], "c3f9a0122");
        assert!(c.matching("бухгалтерия").is_empty());
        assert_eq!(c.matching("c7b21f").ids(), ["c7b21ffff"]);
    }
}
