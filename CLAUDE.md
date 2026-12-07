# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

`iptivi` — десктопный IPTV-плеер для Linux (Rust, edition 2024). UI на GPUI (`gpui-ce`), видео через libmpv, данные в SQLite. README, правил Cursor/Copilot и CI в репозитории нет.

## Commands

```
cargo build            # нужны системные libmpv и заголовки X11
cargo run              # запуск GUI
cargo run -- --size 1600x900 --view epg   # размер окна; стартовый экран: home | epg | settings | phone
cargo run -- --import <m3u путь или URL>  # импорт без GUI (+ EPG из url-tvg, если он есть)
cargo test             # unit-тесты лежат внутри модулей (#[cfg(test)])
cargo test <имя>       # один тест, например: cargo test catchup
```

Линтера и форматтера в конфигурации нет (стандартные `cargo clippy` / `cargo fmt`).

Переменные окружения и пути:
- `IPTIVI_NATIVE_WAYLAND=1` — не принуждать X11/XWayland (см. ниже, почему это важно).
- БД: `~/.local/share/iptivi/iptivi.db`; лог: `~/.local/share/iptivi/logs/iptivi.log` (с ротацией).

## Architecture

Один бинарь, модули в `src/`. Главное, что нужно знать наперёд:

- **Видео встроено через X11 `wid`.** `player.rs` создаёт дочернее X11-окно (`X11VideoSurface`) внутри окна GPUI, а libmpv рисует в него (`MpvEngine`). Поэтому `main.rs` в начале удаляет `WAYLAND_DISPLAY`, если есть `DISPLAY`: нужен XWayland. Окно видео «прозрачно» для мыши (пустая Input Shape), события доходят до GPUI. Нативный Wayland видео не покажет.
- **libmpv требует `LC_NUMERIC=C`.** `main.rs` ставит эту локаль до любого вызова mpv; не убирать.
- **`app.rs` (~3900 строк) — почти весь UI.** Структура `IptiviApp` хранит всё состояние (каналы, фильтры, EPG, OSD, настройки); отрисовка и обработка клавиш/мыши — в одном файле. Тяжёлые операции (импорт, обновление) идут в `std::thread::spawn`, а результат возвращается через `import_in_progress` / `import_result` (`Arc<AtomicBool>` / `Arc<Mutex<..>>`) и подхватывается при отрисовке.
- **Память и сеть (проверено замерами).** Видео идёт через `vo=gpu` + OpenGL с запасным `x11` (Vulkan давал +220 МБ). Размер буфера mpv выбирается по объёму ОЗУ (`BufferTier` в `player.rs`). Переключение режима «обычный / слабый компьютер» пересоздаёт `MpvEngine` на лету (`set_decode_mode` в `app.rs`). Импорт идёт на отдельном соединении (`Database::reopen`), чтобы окно не зависало; EPG сначала попадает во временный файл `*.staging` рядом с базой. HTTP-загрузка без общего лимита времени, только лимит на «молчание» (`open_location_reader`). Перемотка в будущее запрещена: `seek_back`, `seek_forward`, `start_archive_at` в `app.rs`.
- **Главная страница и статистика.** Экран `ActiveView::Home` рисуется в `src/app/home_view.rs`: горизонтальные полки плиток («Продолжить», «Избранное», «Обычно в это время», «Чаще всего», «Попробуйте новое»). Правила подбора и формулировки лежат отдельно в `src/home.rs` (чистые функции с тестами). Просмотр считается после 2 минут на канале (таблица `watch_log`, хранится только на устройстве, ключ — URL канала); место остановки в архиве — таблица `resume_pos`. Прокрутка везде должна работать кликом (`scroll_controls`): колёсико мыши у пользователей ненадёжно.
- **Настройка с телефона.** `src/phone_setup.rs` на время открытого экрана поднимает маленький HTTP-сервер в домашней сети с секретным адресом (токен), принимает только ссылки `http(s)`, живёт до 15 минут; QR рисует `src/app/phone_view.rs` (крейт `qrcode`). Запуск без UI: `--view phone`.
- **Каталоги.** Каждый источник в таблице `sources` — отдельный каталог с типом (`CatalogKind`: сейчас реально только `Iptv`, `Zala` зарезервирован). На экране всегда один активный каталог (`active_catalog`, переключатель в шапке главной и клавиша `C`); `self.channels` содержит только его каналы, передачи (`epg_programs.source_id`) у каждого каталога свои. Zala не подключён: его потоки защищены DRM (Verimatrix/PlayReady), плеер без DRM их не покажет.
- **Видеоокно лежит поверх интерфейса.** В полном экране панель управления рисуется поверх картинки, а нижняя часть видеоокна вырезается через X11 Shape (`player.rs::set_bounds`, `clip_bottom`). Кнопки и подсказки поверх видео обычным GPUI-элементом не покажешь.
- **`db.rs` — единственный доступ к SQLite** (WAL). Одно соединение в `Arc<Mutex<Database>>`. Хранит источники, каналы, скрытые группы, избранное, EPG, настройки. Импорт M3U/XMLTV — потоковый и атомарный (`import_m3u_atomic`, `import_xmltv_atomic`, пачками по 5000). EPG старше 7 дней чистится при старте.
- **Разбор данных:** `m3u.rs` (M3U-заголовок и каналы), `xmltv.rs` (потоковый `quick_xml`, файлы до сотен МБ), `models.rs` (`Channel`, `EpgProgram`, `CatchupType`, `AppSettings`). Источник открывается через `app::open_location_reader`: файл или http(s), gzip определяется автоматически.
- **`catchup.rs`** строит URL архива по типу провайдера (default, flussonic, shift, append, xtream), учитывает `catchup-days` и сдвиг `tvg-shift`.
- **`search.rs`** — фильтр списка каналов по группе и словам запроса; возвращает индексы в `Vec<Channel>` (рассчитан на 10k каналов).
- **`logos.rs`** — дисковый кэш логотипов с ограничением по размеру; **`logger.rs`** — файловый лог и panic hook; **`single_instance.rs`** — блокировка файлом и Unix-сокет: второй запуск поднимает окно первого.
