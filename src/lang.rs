//! The plugin's own words in the call's language. Markup («», ‹›, {}, •, ↳, refs) is the same in both,
//! and chat and argument parsing (stems, cues, dates) always handles both.

use mostik_plugin_api::{Lang, guest};

/// Picks by the call's language.
pub fn either<T>(ru: T, en: T) -> T {
    match guest::lang() {
        Lang::Ru => ru,
        Lang::En => en,
    }
}

/// `format!` with a template per language, same arguments.
macro_rules! tr {
    ($ru:literal, $en:literal $(, $($args:tt)*)?) => {
        match ::mostik_plugin_api::guest::lang() {
            ::mostik_plugin_api::Lang::Ru => format!($ru $(, $($args)*)?),
            ::mostik_plugin_api::Lang::En => format!($en $(, $($args)*)?),
        }
    };
}
pub(crate) use tr;

/// `n` with its noun: Russian 1/2/5 forms, English singular/plural.
pub fn plural(n: usize, ru: [&str; 3], en: [&str; 2]) -> String {
    let ru = match (n % 10, n % 100) {
        (_, 11..=14) => ru[2],
        (1, _) => ru[0],
        (2..=4, _) => ru[1],
        _ => ru[2],
    };
    let en = if n == 1 { en[0] } else { en[1] };
    format!("{n} {}", either(ru, en))
}

pub fn messages(n: usize) -> String {
    plural(n, ["сообщение", "сообщения", "сообщений"], ["message", "messages"])
}

pub fn chats(n: usize) -> String {
    plural(n, ["чат", "чата", "чатов"], ["chat", "chats"])
}

/// Tail for a truncated list: ` и ещё 3`.
pub fn and_more(n: usize) -> String {
    match n {
        0 => String::new(),
        n => tr!(" и ещё {n}", " and {n} more"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mostik_plugin_api::guest::in_lang;

    #[test]
    fn numbers_take_their_words() {
        in_lang(Lang::Ru, || {
            let said: Vec<String> = [0, 1, 2, 5, 11, 21, 22, 112].map(messages).into();
            assert_eq!(
                said,
                [
                    "0 сообщений",
                    "1 сообщение",
                    "2 сообщения",
                    "5 сообщений",
                    "11 сообщений",
                    "21 сообщение",
                    "22 сообщения",
                    "112 сообщений"
                ]
            );
            assert_eq!(and_more(2), " и ещё 2");
        });
        in_lang(Lang::En, || {
            assert_eq!(
                (messages(1), messages(21), chats(0)),
                ("1 message".into(), "21 messages".into(), "0 chats".into())
            );
            assert_eq!(and_more(0), "");
        });
    }

    #[test]
    fn a_text_is_in_the_language_of_the_call() {
        let n = 3;
        let text = || tr!("их {n}: {}", "{n} of them: {}", either("да", "yes"));
        assert_eq!(in_lang(Lang::Ru, text), "их 3: да");
        assert_eq!(in_lang(Lang::En, text), "3 of them: yes");
    }
}
