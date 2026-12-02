//! What the plugin is, in the language of the interface: what the user reads and what agents are told.

use mostik_plugin_api::Manifest;

use crate::lang::either;

/// The plugin as the user knows it.
pub fn name() -> &'static str {
    either("MCP для агентов", "MCP for agents")
}

pub fn manifest() -> Manifest {
    Manifest {
        id: "agents.mcp".into(),
        name: name().into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: either(
            "ИИ-агенты (MCP) читают разрешённые чаты и текстовые файлы в них, ждут сообщений, собирают требования к \
             задачам и пишут от вашего имени там, где вы разрешили.",
            "AI agents (MCP) read the chats you allowed and the text files in them, wait for messages, gather \
             requirements and write in your name where you allow it.",
        )
        .into(),
        ..Manifest::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mostik_plugin_api::{Lang, guest::in_lang};

    #[test]
    fn mostik_takes_both_manifests_for_one_plugin() {
        let [ru, en] = Lang::ALL.map(|l| in_lang(l, manifest));
        ru.validate().unwrap();
        en.validate().unwrap();
        assert!(ru.same_but_texts(&en) && en.same_but_texts(&ru));
        assert_eq!(
            (ru.name.as_str(), en.name.as_str()),
            ("MCP для агентов", "MCP for agents")
        );
    }
}
