//! Words hinting at a decision, requirement or question. A weak signal: it only marks lines to read
//! first and filters nothing.

use crate::lang::either;
use crate::text::{fold, word_char};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Cancelled,
    Barred,
    Decision,
    Requirement,
    Open,
    Deadline,
    Owner,
    Defect,
    Reason,
    Question,
}

impl Cue {
    pub fn label(self) -> &'static str {
        match self {
            Cue::Cancelled => either("отмена", "cancelled"),
            Cue::Barred => either("запрет", "restriction"),
            Cue::Decision => either("решение", "decision"),
            Cue::Requirement => either("требование", "requirement"),
            Cue::Open => either("открыто", "open"),
            Cue::Deadline => either("срок", "deadline"),
            Cue::Owner => either("кто делает", "who does it"),
            Cue::Defect => either("дефект", "defect"),
            Cue::Reason => either("почему", "why"),
            Cue::Question => either("вопрос", "question"),
        }
    }
}

/// Cue words per kind, both languages, folded: word start, whole word after `=`, or phrase.
const CUES: &[(Cue, &[&str])] = &[
    (
        Cue::Cancelled,
        &[
            "передума",
            "отмен",
            "откат",
            "=забей",
            "не актуальн",
            "неактуальн",
            "поправка",
            "перерешал",
            "по-старому",
            "больше не ",
            "уже не нужн",
            "scratch that",
            "never mind",
            "=revert",
            "rolled back",
            "no longer",
            "superseded",
            "instead of",
        ],
    ),
    (
        Cue::Barred,
        &[
            "=нельзя",
            "не должн",
            "ни в коем",
            "запрещ",
            "не трога",
            "вне рамок",
            "вне скоупа",
            "не в этом релизе",
            "=лимит",
            "ограничен",
            "обратн",
            "must not",
            "out of scope",
            "not allowed",
            "backward compat",
            "only if",
        ],
    ),
    (
        Cue::Decision,
        &[
            "решили",
            "решено",
            "решение",
            "договорил",
            "остановились на",
            "в итоге",
            "=итого",
            "по итогу",
            "зафиксир",
            "фиксируем",
            "утверд",
            "согласовал",
            "=делаем",
            "оставляем",
            "берем ",
            "пусть будет",
            "decided",
            "agreed",
            "let's go with",
            "we'll use",
            "settled",
            "=final",
            "approved",
        ],
    ),
    (
        Cue::Requirement,
        &[
            "=должен",
            "=должна",
            "=должно",
            "=должны",
            "=нужно",
            "=надо",
            "необходимо",
            "обязательно",
            "требует",
            "хотим чтобы",
            "хотим, чтобы",
            "ожида",
            "критери",
            "приемк",
            "по тз",
            "=must",
            "=should",
            "required",
            "expected",
            "acceptance",
        ],
    ),
    (
        Cue::Open,
        &[
            "пока не ясно",
            "пока не решили",
            "открытый вопрос",
            "надо обсудить",
            "обсудим",
            "вернемся",
            "уточню",
            "жду ответа",
            "напоминаю",
            "подвисло",
            "=tbd",
            "open question",
            "need to discuss",
            "get back",
            "any update",
            "=ping",
            "=bump",
        ],
    ),
    (
        Cue::Deadline,
        &[
            "дедлайн",
            "к релизу",
            "до конца недели",
            "до пятницы",
            "до понедельника",
            "=срочно",
            "перенос",
            "сдвиг",
            "=deadline",
            "=eta",
            "=asap",
            "by friday",
            "postpone",
        ],
    ),
    (
        Cue::Owner,
        &[
            "=возьму",
            "=беру",
            "займусь",
            "на мне",
            "ответственн",
            "кто возьмет",
            "передал",
            "i'll take",
            "on me",
            "assigned",
            "who owns",
        ],
    ),
    (
        Cue::Defect,
        &[
            "=баг",
            "=бага",
            "баги",
            "ошибк",
            "пада",
            "не работает",
            "воспроизв",
            "дубл",
            "таймаут",
            "стектрейс",
            "регресс",
            "костыл",
            "крайн",
            "=bug",
            "=fails",
            "broken",
            "crash",
            "repro",
            "edge case",
            "race condition",
            "timeout",
            "stack trace",
            "regression",
            "workaround",
        ],
    ),
    (
        Cue::Reason,
        &[
            "потому что",
            "так как",
            "из-за",
            "=иначе",
            "зато ",
            "вариант",
            "проще ",
            "лучше ",
            "исторически",
            "намеренно",
            "because",
            "otherwise",
            "trade-off",
            "tradeoff",
            "alternative",
            "on purpose",
            "historically",
        ],
    ),
];

const ASKING: &[&str] = &[
    "подскаж",
    "кто знает",
    "кто-нибудь знает",
    "правильно понимаю",
    "верно понимаю",
    "верно ли",
    "можно ли",
    "нужно ли",
    "есть ли",
    "в курсе ли",
    "does anyone",
    "do we know",
    "should we",
    "can we",
    "am i right",
];

/// Chars scanned: the head and tail of a text.
const START: usize = 800;
const END: usize = 400;

/// Folded text indexed by word starts: ~200 cues to look up.
struct Starts {
    folded: String,
    /// Word starts by first letter.
    at: Vec<(char, usize)>,
}

impl Starts {
    fn of(s: &str) -> Self {
        let folded = fold(&ends(s));
        let mut at = Vec::new();
        let mut inside = false;
        for (i, c) in folded.char_indices() {
            if word_char(c) && !inside {
                at.push((c, i));
            }
            inside = word_char(c);
        }
        at.sort_unstable();
        Starts { folded, at }
    }

    fn has(&self, cue: &str) -> bool {
        let (word, whole) = cue.strip_prefix('=').map_or((cue, false), |w| (w, true));
        let Some(first) = word.chars().next() else {
            return false;
        };
        let from = self.at.partition_point(|(c, _)| *c < first);
        self.at[from..]
            .iter()
            .take_while(|(c, _)| *c == first)
            .map(|(_, i)| &self.folded[*i..])
            .any(|rest| rest.starts_with(word) && !(whole && rest[word.len()..].starts_with(word_char)))
    }
}

/// Head and tail of a long text; short ones whole.
fn ends(s: &str) -> std::borrow::Cow<'_, str> {
    // Chars never outnumber bytes.
    if s.len() <= START + END {
        return s.into();
    }
    let n = s.chars().count();
    if n <= START + END {
        return s.into();
    }
    let head: String = s.chars().take(START).collect();
    let tail: String = s.chars().skip(n - END).collect();
    // Do not start the tail mid-word.
    let tail = tail.find(|c: char| !word_char(c)).map_or("", |at| &tail[at..]);
    format!("{head}\n{tail}").into()
}

/// Up to `max` cues of `s`, question last.
pub fn cues(s: &str, max: usize) -> Vec<Cue> {
    let starts = Starts::of(s);
    let mut out: Vec<Cue> = CUES
        .iter()
        .filter(|(_, words)| words.iter().any(|w| starts.has(w)))
        .map(|(cue, _)| *cue)
        .take(max)
        .collect();
    if out.len() < max && asks(&starts) {
        out.push(Cue::Question);
    }
    out
}

/// A word ending in `?` (not a URL) or question words.
pub fn question(s: &str) -> bool {
    let s = ends(s);
    // `?` check needs no folding.
    marked(&s) || {
        let starts = Starts::of(&s);
        ASKING.iter().any(|w| starts.has(w))
    }
}

fn asks(starts: &Starts) -> bool {
    marked(&starts.folded) || ASKING.iter().any(|w| starts.has(w))
}

fn marked(s: &str) -> bool {
    s.contains('?')
        && s.split_whitespace().any(|w| {
            let end = w.trim_end_matches([')', '»', '"', '\'', '*', '_', '.', ',', '!', '…']);
            end.ends_with('?') && !w.contains("://")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mostik_plugin_api::{Lang, guest::in_lang};

    #[test]
    fn cues_go_by_the_starts_of_words() {
        assert_eq!(cues("Решили: отменяем рассылку", 2), [Cue::Cancelled, Cue::Decision]);
        assert_eq!(cues("Решили: отменяем рассылку", 1), [Cue::Cancelled]);
        assert_eq!(cues("Поле должно быть пустым", 2), [Cue::Requirement]);
        assert_eq!(cues("Приёмка завтра", 2), [Cue::Requirement]);
        assert_eq!(cues("We agreed, scratch that", 2), [Cue::Cancelled, Cue::Decision]);
        // Not mid-word, nor a prefix of a whole word.
        for none in ["беспадежный", "багет", "привет", "pingpong"] {
            assert_eq!(cues(none, 2), [], "{none}");
        }
        // Long text: head and tail only.
        let long = format!("Решили: {} а зачем?", "пункт ".repeat(2000));
        assert_eq!(cues(&long, 2), [Cue::Decision, Cue::Question]);
        assert_eq!(
            cues(&format!("{}отменяем{}", "пункт ".repeat(500), " пункт".repeat(500)), 2),
            []
        );
        assert_eq!(
            cues(&format!("{}отменяем{}", "я".repeat(3000), "я".repeat(END - 8)), 2),
            []
        );
        assert_eq!(in_lang(Lang::Ru, || Cue::Decision.label()), "решение");
        assert_eq!(in_lang(Lang::En, || Cue::Decision.label()), "decision");
    }

    #[test]
    fn questions_go_by_signs_and_words() {
        for s in [
            "Как быть?",
            "(а зачем?)",
            "что??",
            "Подскажите порядок полей",
            "Верно ли это",
            "does anyone know",
        ] {
            assert!(question(s), "{s}");
        }
        for s in ["", "Готово!", "https://a.ru/x?", "см. https://a.ru/x?y=1 там", "a?b"] {
            assert!(!question(s), "{s}");
        }
    }
}
