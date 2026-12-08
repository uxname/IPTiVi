<p align="center">
  <img src="assets/logo.png" alt="Логотип IPTiVi" width="160">
</p>

<h1 align="center">IPTiVi</h1>

[![CI](https://github.com/uxname/IPTiVi/actions/workflows/ci.yml/badge.svg)](https://github.com/uxname/IPTiVi/actions/workflows/ci.yml)
[![Лицензия: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Релиз](https://img.shields.io/github/v/release/uxname/IPTiVi)](https://github.com/uxname/IPTiVi/releases)

**Спокойный IPTV-плеер для телевизоров на Linux.** Крупные кнопки и текст, мышь и клавиатура, инструкция не нужна.
Написан на Rust, интерфейс на GPUI, видео через libmpv.

[English](README.md) · Русский

> **В IPTiVi нет ни каналов, ни плейлистов.** Вы подключаете свой источник, полученный законным путём
> (M3U-список и, по желанию, телепрограмму XMLTV от провайдера). За то, что вы смотрите, отвечаете вы.

## Для кого

Для тех, кто садится перед телевизором или медиакомпьютером на Linux с беспроводной мышью и проводной клавиатурой и
просто хочет смотреть. Интерфейс увеличивается под телевизор 1080p, колёсико мыши не обязательно (везде есть кнопки),
каждое состояние объясняется простыми словами.

## Возможности

- Списки M3U (файл или ссылка http/https, gzip) и телепрограмма XMLTV; загрузка идёт в фоне.
- Несколько каталогов, избранное, группы, поиск, «Прошлый канал», главная («Продолжить», «Обычно в это время», «Чаще всего»).
- Телепрограмма: клик по прошедшей передаче сразу включает архив.
- Перемотка, пауза. Пауза у канала без архива пишется на диск, пока хватает места, и программа честно пишет
  «можно стоять ещё около N минут». Полоса перемотки разными цветами показывает, куда можно перемотать, а куда нет.
- Титры поверх видео (канал, что идёт, что дальше) на тёмной подложке: читаются на любом кадре.
- Режим «слабый компьютер» (программное декодирование).
- Добавление списка с телефона: QR-код открывает короткоживущую страницу в домашней сети.
- «Отменить» вместо «Вы уверены?», понятный баннер «Нет интернета», подсказка при первом запуске, скрытый указатель в полном экране.

## Требования

- Linux x86_64 с **X11 или XWayland** (на «чистом» Wayland видео встроить нельзя).
- AppImage: glibc ≥ 2.36 — Debian 12 и новее, Ubuntu 24.04 и новее. **Ubuntu 22.04 не поддерживается.**
- Системные библиотеки графики (OpenGL/EGL, X11, xkbcommon, fontconfig, freetype) — есть в любой графической системе.
  На «голой» системе (Debian/Ubuntu) поставьте их один раз; проверено на Debian 12 и Ubuntu 24.04:
  ```sh
  sudo apt install libfontconfig1 libfreetype6 libx11-6 libx11-xcb1 libxcb1 libxkbcommon0 libxkbcommon-x11-0 \
    libwayland-client0 libgl1 libegl1 libvulkan1 libdrm2 libgbm1
  ```
- Встроенного обновления нет: новые версии лежат на странице [Releases](https://github.com/uxname/IPTiVi/releases), файл заменяется вручную.

## Установка (AppImage)

Скачайте последний `iptivi-<версия>-x86_64.AppImage` и файл `.sha256` со страницы
[Releases](https://github.com/uxname/IPTiVi/releases), затем:

```sh
sha256sum -c iptivi-*.AppImage.sha256     # должно быть: OK
chmod +x iptivi-*.AppImage
./iptivi-*.AppImage
```

Без FUSE: `APPIMAGE_EXTRACT_AND_RUN=1 ./iptivi-*.AppImage`.

AppImage несёт свои libmpv и ffmpeg (Debian 12) и **сам не обновляется**: ставьте новую версию раз в 3–6 месяцев.
Подробности — в [packaging/README.md](packaging/README.md).

## Сборка из исходников

Пакеты и команды — в [английском README](README.md#build-from-source). Нужен Rust 1.96+, затем `cargo build --release`,
`cargo test`. AppImage: `packaging/build-appimage.sh` (нужен Docker).

## Запуск и клавиши

`iptivi`, `iptivi --size 1600x900`, `iptivi --view home|epg|settings|phone`, `iptivi --import <путь или ссылка>`.
Клавиши: ↑ ↓ каналы, 0–9 номер, ← → перемотка на 15 с, Пробел пауза, F полный экран, M звук, + − громкость,
G программа, S избранное, L найти в списке, C следующий список, B прошлый канал, / поиск, Esc закрыть.
Колёсико над видео каналы **не** переключает (так задумано).

## Данные и приватность

Всё хранится только на устройстве: база (`~/.local/share/iptivi/iptivi.db`, права 0600), журнал, кэш логотипов.
Ссылки провайдеров содержат секретные ключи, поэтому в журнал попадают только схема и хост. Никакой телеметрии нет.
Повреждённая база откладывается в сторону, создаётся новая. См. [SECURITY.md](SECURITY.md) и [SECURITY-AUDIT.md](SECURITY-AUDIT.md).

## Вклад

Замечания и pull request'ы приветствуются: [CONTRIBUTING.md](CONTRIBUTING.md), [Кодекс поведения](CODE_OF_CONDUCT.md).
**Никогда не публикуйте в issue настоящие ссылки провайдеров, плейлисты и журналы без правки.**

## Лицензия

[GPL-3.0-or-later](LICENSE). В AppImage лежат сторонние библиотеки под своими лицензиями: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
