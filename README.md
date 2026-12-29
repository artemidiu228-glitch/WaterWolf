# Waterwolf

Личный браузер в стиле Firefox на Rust + движке Servo. Только для себя: без телеметрии, синхронизации и автообновлений.

![логотип](logo/waterwolf-logo.png)

## Что уже есть

- Движок **Servo 0.9** (WebRender + Stylo + SpiderMonkey) — собран из исходников в `~/Downloads/wolfity/servo`, артефакты переиспользуются.
- Оболочка **Waterwolf** на `egui 0.38` + `winit 0.30`:
  - окно без системной рамки, как в Firefox: вкладки в заголовке (favicon, заголовок, закрытие, «+», средний клик закрывает, Ctrl+T/W/Tab/1–9), перетаскивание вкладок для смены порядка, правый клик по вкладке — меню (дублировать, выгрузить из памяти, закрыть, закрыть другие), Ctrl+Shift+T — вернуть закрытую вкладку, перетаскивание окна за вкладку или пустую часть шапки, двойной клик — развернуть, свои кнопки свернуть / развернуть / закрыть, изменение размера за края и углы;
  - сессия сохраняется в `%LOCALAPPDATA%\Waterwolf\session.json`: при запуске без URL вкладки прошлого раза восстанавливаются (активная загружается сразу, остальные — выгруженными, с заголовками, и подгружаются при выборе);
  - панель навигации: назад / вперёд / обновить-стоп / домой, омнибокс (URL или поиск Google, Ctrl+L, Alt+D), кнопка-волк с меню;
  - стартовая страница в стиле Waterwolf: логотип, поиск, быстрые ссылки;
  - статусная строка ссылки, индикатор загрузки, масштаб страницы (Ctrl+±/0), полный экран (F11), «О Waterwolf»;
  - тёмная тема «сталь + ледяной синий» из логотипа, встроенные шрифты **Golos Text** (интерфейс) + **Unbounded** (надпись Waterwolf); варианты пар — в `docs/fonts-preview.html`.
- Скорость и память: GUI-subsystem (без мелькающего окна консоли), ленивая инициализация движка (стартовая страница рисуется без Servo, движок собирается при первом переходе на сайт), окно на экране за ~260 мс, ~58 МБ RAM на стартовой странице; релиз собирается с `lto = "thin"`, `codegen-units = 1`, `strip = true`. Трассировка фаз старта: `WATERWOLF_TIMING=1`.
- Экономия RAM: авто-выгрузка фоновых вкладок (не больше 3 загруженных, `WATERWOLF_MAX_LOADED_TABS`; фоновые старше 2 минут выгружаются, вкладка остаётся с URL/заголовком/favicon и перезагружается при выборе), idle-trim рабочего набора (8 с без ввода в неактивном окне / 45 с в активном), дисковый HTTP-кэш Servo в `%LOCALAPPDATA%\Waterwolf\cache`. 10 вкладок — ~190 МБ вместо 2.6 ГБ у Firefox, после простоя ~25 МБ.

## Сборка и запуск

```powershell
cd C:\Users\degradant\Documents\wolfity
$env:PATH = "$HOME\.cargo\bin;$env:PATH"
cargo build --release
& ..\..\Downloads\wolfity\servo\target\release\waterwolf.exe
# или сразу с сайтом:
& ..\..\Downloads\wolfity\servo\target\release\waterwolf.exe https://en.wikipedia.org/wiki/Wolf
# открыть сразу на втором мониторе (и развёрнутым):
& ..\..\Downloads\wolfity\servo\target\release\waterwolf.exe --monitor 2 --maximized
```

Аргументы командной строки: `--monitor N` (1 — основной монитор, 2 — второй и т. д.; окно открывается по центру выбранного экрана, минуя основной), `--maximized` (развернуть), остальные аргументы — URL, каждый открывается в своей вкладке.

Для тестовых скриптов: `tools/hidden.sh '<команда>'` запускает команду без мелькающего окна консоли, `tools/launch-waterwolf.ps1 -Monitor 2` — запуск браузера сразу на втором экране. `tools/send-input.ps1` и `tools/focus-window.ps1` (синтетические клавиатура/мышь) отключены без переменной `WATERWOLF_ALLOW_SYNTHETIC_INPUT=1` и запускаются только с явного согласия владельца машины.

Нюансы окружения:

- `.cargo/config.toml` направляет `target-dir` в `~/Downloads/wolfity/servo/target`, поэтому `waterwolf.exe` появляется рядом с `servoshell.exe` и уже готовыми DLL (ANGLE `libEGL/libGLESv2`, VC runtime).
- `rust-toolchain.toml` фиксирует `1.99.1-x86_64-pc-windows-msvc` — тот же тулчейн, которым собран Servo.
- Движок подключён как path-зависимость на локальный клон Servo (`../../Downloads/wolfity/servo/components/servo`) с тем же набором фич, что у `servoshell` (`--media-stack dummy`).
- Профиль (кэш, storage) лежит в `%LOCALAPPDATA%\Waterwolf`.

## Структура

```
Cargo.toml                     воркспейс
crates/waterwolf-app/            приложение (бинарь waterwolf)
  src/main.rs                  точка входа
  src/app.rs                   winit-цикл, маршрутизация ввода chrome ↔ WebView, шорткаты
  src/engine.rs                Servo, вкладки, WebView-делегаты, действия браузера
  src/ui.rs                    Firefox-подобный chrome на egui (вкладки, омнибокс, стартовая)
  src/theme.rs                 палитра и шрифты Waterwolf
  src/assets.rs                встроенный логотип (logo/png/*.png)
  src/input.rs                 курсоры winit ↔ Servo
  src/keyutils.rs              трансляция клавиш (адаптировано из servoshell, MPL-2.0)
benchmarks/                    замеры Firefox и Servo
tools/                         скрипты замеров/скриншотов/перемещения окна
logo/                          логотип и иконки
PLAN.md                        план развития
```

## Дальше (этап 1)

- [x] выгрузка фоновых вкладок (главный рычаг по RAM при 10+ вкладках), перетаскивание вкладок, меню вкладки, Ctrl+Shift+T, восстановление сессии при запуске;
- [ ] закладки, история, загрузки, поиск по странице;
- [ ] настройки (тема, поисковик, домашняя страница), страница `waterwolf://settings`;
- [ ] контекстное меню страницы, диалоги (`<select>`, alert/confirm/prompt, выбор файла) через `show_embedder_control`;
- [x] LTO-сборка (`lto = "thin"`, `codegen-units = 1`, `strip = true` в `[profile.release]`);
- [ ] сборка с GStreamer (видео/аудио) и замеры против Firefox.
