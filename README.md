# MCP для агентов

Плагин [Мостика](https://github.com/mostik-dev/Mostik): ИИ-агенты (Claude Code, Codex, Cursor и другие клиенты MCP) читают
разрешённые вами чаты Телемоста и текстовые файлы в них, ждут новых сообщений, собирают требования к задачам и пишут от
вашего имени там, где вы разрешили. С агентом по MCP говорит Мостик; плагин читает чаты только через него, ничего не
хранит между вызовами и сам ничего не отправляет: сообщение уходит, только если это разрешили вы.

## Инструменты

- **Чаты и поиск:** `list_sources`, `search_messages`, `find_discussions`, `read_discussion`, `read_chat`, `read_file`,
  `list_participants`.
- **Анализ:** `statement_history`, `trace_artifact`, `open_questions`, `check_evidence`, `waiting_for_me`.
- **События и запись:** `wait_for_messages`, `send_message`, `draft_message`, `request_access`.
- **Сценарии:** `collect_requirements` (собрать требования к задаче), `watch_chats` (следить за чатами и действовать).

Плагин работает по-русски или английски (как интерфейс Мостика).

## Установка

1. Скачайте `mostik_plugin_mcp.wasm` из [Releases](../../releases) или соберите сами.
2. В настройках Мостика откройте «Плагины» и нажмите «Установить плагин…». Нужен Мостик с API плагинов 4.
3. На странице плагина откройте «Доступ к чатам» и «Как подключить агента».

Старый плагин «Исследование задач» (`local.task-research`) перед установкой удалите: у него те же инструменты.

## Сборка

```bash
rustup target add wasm32-unknown-unknown
cargo test
cargo build --release --target wasm32-unknown-unknown
# target/wasm32-unknown-unknown/release/mostik_plugin_mcp.wasm
```

Работа идёт в ветке `dev`. CI проверяет формат, clippy и тесты и собирает модуль на каждый push в `dev` и `main` и на
pull request (артефакт `mostik-plugin-mcp-X.Y.Z`). Слияние `dev` в `main` публикует модуль в Releases с тегом `vX.Y.Z`:
X.Y берётся из `Cargo.toml`, Z на единицу больше последнего релиза `vX.Y.*`. Для новой функции поднимите X.Y в `Cargo.toml`.
