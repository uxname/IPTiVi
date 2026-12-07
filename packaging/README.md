# Поставка iptivi: AppImage

Один файл `packaging/out/iptivi-<версия>-<хеш коммита>-x86_64.AppImage`. Версия берётся из `Cargo.toml`,
хеш — из git (`-dirty` в конце значит, что код в `src/` отличается от коммита).

Сборка одной командой (нужен docker):

    packaging/build-appimage.sh

Сборка идёт в контейнере Debian 12 (glibc 2.36): на новой системе собранный файл не запустился бы на более старой.

## Где работает
- **Минимум: glibc 2.36** — Debian 12 и новее, Ubuntu 24.04 и новее.
- **Ubuntu 22.04 не поддерживается** (glibc 2.35).
- Только x86_64, X11 или XWayland (как и сама программа).
- Установка библиотек не нужна: внутрь вложены libmpv, ffmpeg и их зависимости, а также libasound, libjack,
  libpipewire, libfribidi, libharfbuzz, libusb.
- **Не вложены** (берутся из системы, иначе не подойдёт к драйверу видеокарты): libGL, libGLX, libEGL, libOpenGL, libvulkan,
  libdrm, libgbm, libX11, libxcb (основная), libwayland, libxkbcommon, libfontconfig, libfreetype, libnvidia, libcuda.
  На телевизоре с графической оболочкой они уже есть; на «голом» сервере — нет.
- Аппаратное декодирование: загрузчики libva/libvdpau вложены, драйверы (iHD, radeonsi и т. д.) берутся из системы.

## Запуск
    chmod +x iptivi-*.AppImage && ./iptivi-*.AppImage
Без FUSE (контейнер, часть ТВ-систем): `APPIMAGE_EXTRACT_AND_RUN=1 ./iptivi-*.AppImage`.

## Инструменты сборки
Скачиваются при первой сборке в `packaging/tools/` (в git не попадают, кроме `SHA256SUMS`) только с официальных
релизов на github.com, версии закреплены:

| Файл | Источник | Версия |
|---|---|---|
| linuxdeploy-1-alpha-20251107-1-x86_64.AppImage | github.com/linuxdeploy/linuxdeploy | 1-alpha-20251107-1 |
| appimagetool-1.9.1-x86_64.AppImage | github.com/AppImage/appimagetool | 1.9.1 |

Суммы sha256 (лежат в `packaging/tools/SHA256SUMS`, при каждой сборке проверяются):

    c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d  linuxdeploy-1-alpha-20251107-1-x86_64.AppImage
    ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0  appimagetool-1.9.1-x86_64.AppImage

**Честно: суммы взяты при первом скачивании. Подлинность файлов заранее не проверялась** (подписи и
опубликованных контрольных сумм мы не сверяли). Сумма защищает от подмены *после* первого раза, но не от
подмены *до* него.

## Не сделано намеренно
Автообновление, автозапуск, пакеты .deb.

## Что проверено (сборка cb58299, 109 672 952 байт ≈ 105 МБ)
- В чистых `debian:12-slim` и `ubuntu:24.04` с установленными системными пакетами из списка «не вложены» (libx11, libxcb,
  libxkbcommon, libwayland, libvulkan, libfontconfig, libfreetype, libegl, libgl, libgbm, libdrm) `--import` на маленьком
  выдуманном m3u отработал: `Imported channels: 2`, `ldd` недостающего не показывает.
- **Без этих пакетов файл не стартует** (первая же библиотека: `libfontconfig.so.1`). Окно в контейнерах не запускалось,
  видео и звук на реальном телевизоре не проверены.
- Бинарь: 35,5 МБ (release: thin LTO, strip) против 52,9 МБ у прежней сборки на хосте без этих настроек (код в ней был другой).
