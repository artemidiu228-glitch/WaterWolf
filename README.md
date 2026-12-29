# Waterwolf

Личный браузер в стиле Firefox на Rust + движке Servo. Только для себя: без телеметрии, синхронизации и автообновлений.

![логотип](logo/waterwolf-logo.png)

## Что уже есть

- Движок **Servo 0.9** (WebRender + Stylo + SpiderMonkey) — собран из исходников в `~/Downloads/wolfity/servo` с патчами из Heion (`Goddv/servo`, MPL-2.0: Media Source Extensions + GStreamer, `document.all`, перерисовка inline-SVG, `:has()`, `-webkit-box`/`line-clamp`, `background-clip: text`, CSS-счётчики, IndexedDB, Web Locks и др.) и патчами Stylo оттуда же (container queries, `-webkit-box`, page color schemes, script animations).
- Оболочка **Waterwolf** на `egui 0.38` + `winit 0.30`:
  - окно без системной рамки, как в Firefox: вкладки в заголовке (favicon, заголовок, закрытие, «+», средний клик закрывает, Ctrl+T/W/Tab/1–9), перетаскивание вкладок для смены порядка, правый клик по вкладке — меню (дублировать, выгрузить из памяти, закрыть, закрыть другие), Ctrl+Shift+T — вернуть закрытую вкладку, перетаскивание окна за вкладку или пустую часть шапки, двойной клик — развернуть, свои кнопки свернуть / развернуть / закрыть, изменение размера за края и углы; вертикальные вкладки слева как в Firefox (включаются в настройках или в меню-волке: панель «Вкладки» с favicon, заголовками, закрытием, перетаскиванием, правым кликом и кнопкой «+»);
  - сессия сохраняется в `%LOCALAPPDATA%\Waterwolf\session.json`: при запуске без URL вкладки прошлого раза восстанавливаются (активная загружается сразу, остальные — выгруженными, с заголовками, и подгружаются при выборе);
  - панель навигации: назад / вперёд / обновить-стоп / домой, омнибокс (URL или поиск DuckDuckGo, Ctrl+L, Alt+D; процент-кодировка не-ASCII в адресе показывается читаемо — `…/wiki/Заглавная_страница`), кнопка-волк с меню;
  - стартовая страница в стиле Waterwolf: логотип, поиск, быстрые ссылки с настоящими favicon сайтов (загружаются по HTTP и кэшируются в `%LOCALAPPDATA%\Waterwolf\favicons`, пока иконки нет — цветной кружок с буквой) и еле заметные обои — картина «Одинокий волк» Альфреда Вереуш-Ковальского (public domain, `assets/wallpaper/wolves.jpg`): декодируется в фоновом потоке и рисуется под контентом с прозрачностью ~18% и плавным растворением к верху и низу;
  - страницы: контекстное меню (вырезать / копировать / вставить / выделить всё, назад / вперёд / обновить, у ссылки — «Открыть в новой вкладке» и «Копировать ссылку»), элементы форм — выпадающий список `<select>`, диалоги `alert` / `confirm` / `prompt`, выбор файла `<input type=file>` (нативный диалог Windows, мультивыбор и фильтры `accept`), выбор цвета `<input type=color>` (встроенная палитра: 16 готовых цветов, ползунки К/З/С, HEX-превью), ввод текста в поля (включая Unicode-ввод), ссылки `target=_blank` и `window.open` по умолчанию открываются в текущей вкладке (как `browser.link.open_newwindow=1` в Firefox; отключается в настройках), Ctrl+клик и «Открыть в новой вкладке» из контекстного меню открывают новую вкладку, полноэкранный режим по запросу страницы (`requestFullscreen` — окно разворачивается на весь экран, F11 выходит); кнопка «Домой» открывает домашнюю страницу или стартовую в текущей вкладке, а не в новой;
  - поиск по странице **Ctrl+F**: панелька с полем, счётчиком «N из M», кнопками ↑/↓/×; Enter — следующее совпадение, Shift+Enter — предыдущее, Esc — закрыть; совпадение выделяется, подсвечивается рамкой-оверлеем и прокручивается в центр экрана (в том числе внутри вложенных прокручиваемых блоков, а оверлей следует за их ручной прокруткой), панель привязана к правому краю с отступом 48 px;
  - история и закладки: `%LOCALAPPDATA%\Waterwolf\history.json` и `bookmarks.json`; звёздочка в омнибоксе (Ctrl+D) добавляет/убирает закладку; подсказки в омнибоксе при вводе (★ закладки, часики история; ↑/↓ выбирают, Enter открывает, Esc закрывает список); встроенная «Библиотека» в духе Firefox: `waterwolf://history` (Ctrl+H), `waterwolf://downloads` (Ctrl+J) и `waterwolf://bookmarks` (Ctrl+Shift+O) — общий каркас с боковой панелью (История / Загрузки / Закладки), строкой поиска в шапке, favicon сайтов, группировкой истории по датам («Сегодня», «Вчера», «Последние 7 дней», «Последние 30 дней», месяцы), кнопкой «Очистить историю», удалением строк ×, статус-строкой «N элементов»; пункты в меню-волке; история хранится до 50 000 записей, строки кэшируются и рисуются только видимые (виртуализация), поэтому большой импортированный список не тормозит;
  - быстрые ссылки на стартовой странице читаются из `%LOCALAPPDATA%\Waterwolf\quick_links.json` (`[{"name": "...", "url": "..."}]`, до 12 плиток; без файла — встроенный набор Wikipedia / YouTube / GitHub / Habr / Reddit / DuckDuckGo), favicon подтягиваются из кэша или догружаются в фоне;
  - загрузки: правый клик по ссылке или картинке → «Сохранить ссылку как…» / «Сохранить изображение как…» — нативный диалог сохранения Windows, фоновая загрузка через WinHTTP с прогрессом, журнал `%LOCALAPPDATA%\Waterwolf\downloads.json`; страница `waterwolf://downloads` (Ctrl+J): прогресс-бар, «Отмена» для активных, «Открыть» / «В папке» и удаление из списка для завершённых; в Servo 0.9 нет embedder-API загрузок, поэтому качает сама оболочка;
  - настройки `waterwolf://settings` (пункт «Настройки» в меню-волке) — плотная двухколоночная страница с карточками: поисковик по умолчанию (DuckDuckGo, Google, Bing или свой шаблон с `%s`), домашняя страница для кнопки «Домой» (пусто — стартовая), переключатели «Вкладки слева», «Ссылки в текущей вкладке» (`target=_blank` / `window.open`), «Восстанавливать сессию», громкость браузера, быстрые переходы к истории / закладкам / загрузкам и очистка истории; хранятся в `%LOCALAPPDATA%\Waterwolf\settings.json`;
  - громкость браузера: спикер-кнопка (mute/unmute) и ползунок в панели навигации справа; значение применяется ко всем `<video>`/`<audio>` на всех вкладках через user-script (`__wwSetVolume`), поэтому громкость работает одинаково на YouTube, YouTube Shorts, TikTok и любых других сайтах, сохраняется между запусками;
  - в движок добавлены `MouseEvent.movementX/movementY` и `PointerEvent.movementX/movementY` (считаются по дельте курсора в `document_event_handler.rs`) — без них не работали drag-слайдеры капчи TikTok и часть canvas-редакторов;
  - в Servo включены CSS/DOM-возможности, выключенные в 0.9 по умолчанию: `:has()`, `:nth-child(… of …)`, `text-overflow`, `appearance`, `word-break: break-word`, `masking`, `overscroll-behavior`, `scrollbar-styling`/`scrollbar-gutter`, `text-wrap: balance/pretty`, `hyphens`, `text-underline-position`, `text-emphasis`, `shape-outside`, `resize`, `zoom`, `column-rule`, `subgrid`, `@scope`, style queries, `scroll-behavior`, SVG-свойства, `text-box`, `white-space-collapse: preserve-spaces`; DOM: `execCommand`, `FontFace`, IndexedDB, IntersectionObserver, Web Animations, WebGL2, StorageManager, Permissions и др.;
  - статусная строка ссылки, индикатор загрузки, масштаб страницы (Ctrl+±/0), полный экран (F11), «О Waterwolf»;
  - тёмная тема «сталь + ледяной синий» из логотипа, встроенные шрифты **Golos Text** (интерфейс) + **Unbounded** (надпись Waterwolf); варианты пар — в `docs/fonts-preview.html`.
- Перенос профиля Firefox: `python tools/import-firefox.py` читает `places.sqlite`, `cookies.sqlite`, `prefs.js`, `storage/default/*/ls/data.sqlite` (Snappy-сжатые значения распаковываются), `favicons.sqlite` и `sessionstore-backups/recovery.jsonlz4` и аккуратно вливает в профиль Waterwolf: историю (17 тыс. записей переносятся за секунды), закладки, cookies (обычные, без partitioned; формат `cookie_jar.json` как у Servo), localStorage (SQLite-база на origin с UUID v5 как у Servo), быстрые ссылки из `browser.newtabpage.pinned`, поисковик из `browser.urlbar.placeholderName`, иконки сайтов в `favicons/`, открытые вкладки в сессию (сливаются с текущими). Перед записью всё копируется в `backup-firefox-<дата>/`; пароли, расширения, IndexedDB, автозаполнение и разрешения сайтов не переносятся — их нет в Waterwolf. Скрипт идемпотентен, есть `--dry-run` и `--force-session`; список публичных суффиксов для `reg_host` лежит в `tools/public_domains.txt` (MPL 2.0, publicsuffix.org).
- Медиа: видео и звук через GStreamer 1.28.10 и Media Source Extensions (YouTube и видеосайты; отдельный pipeline на `SourceBuffer`); в релизном архиве рядом с `waterwolf.exe` лежат нужные DLL и плагины GStreamer (41 плагин + библиотеки, ~53 МБ), медиастек поднимается только при воспроизведении.
- Скорость и память: GUI-subsystem (без мелькающего окна консоли), ленивая инициализация движка (стартовая страница рисуется без Servo, движок собирается при первом переходе на сайт), окно на экране за ~260 мс, ~58 МБ RAM на стартовой странице; релиз собирается с `lto = "thin"`, `codegen-units = 1`, `strip = true`. Трассировка фаз старта: `WATERWOLF_TIMING=1`.
- Комфорт и экономия RAM: фоновые вкладки не выгружаются при переключении — страница остаётся как была (позиция, введённый текст, состояние); выгрузка только при превышении бюджета памяти процесса (рабочий набор больше 1024 МБ, `WATERWOLF_MEMORY_BUDGET_MB`, `0` — отключить; выгружаются самые старые фоновые вкладки, вкладка остаётся с URL/заголовком/favicon) или вручную через меню вкладки «Выгрузить из памяти»; idle-trim рабочего набора (8 с без ввода в неактивном окне / 45 с в активном), дисковый HTTP-кэш Servo в `%LOCALAPPDATA%\Waterwolf\cache`.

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

Быстрые итерации по интерфейсу: `cargo build --profile fast -p waterwolf-app` — профиль `fast` без LTO и с параллельным кодогеном (первая сборка компилирует зависимости один раз, дальше мелкие правки собираются около минуты). Релизные сборки — `cargo build --release` с thin LTO.

Для тестовых скриптов: `tools/hidden.sh '<команда>'` запускает команду без мелькающего окна консоли, `tools/launch-waterwolf.ps1 -Monitor 2` — запуск браузера сразу на втором экране. Отладка страниц: `WATERWOLF_DEBUG_JS=1` печатает сообщения консоли и ошибки JS в stderr (`js [Error] …`), `WATERWOLF_DEBUG_KEYS=1` — входящие клавиши, `WATERWOLF_FPS_LOG=1` (вместе с `WATERWOLF_DEBUG_JS=1`) добавляет в консоль строки `ww-fps fps=… videos=… playing=…` раз в секунду. `tools/send-input.ps1` и `tools/focus-window.ps1` (синтетические клавиатура/мышь) отключены без переменной `WATERWOLF_ALLOW_SYNTHETIC_INPUT=1` и запускаются только с явного согласия владельца машины.

Нюансы окружения:

- `.cargo/config.toml` направляет `target-dir` в `~/Downloads/wolfity/servo/target`, поэтому `waterwolf.exe` появляется рядом с `servoshell.exe` и уже готовыми DLL (ANGLE `libEGL/libGLESv2`, VC runtime).
- `rust-toolchain.toml` фиксирует `1.99.1-x86_64-pc-windows-msvc` — тот же тулчейн, которым собран Servo.
- Движок подключён как path-зависимость на локальный клон Servo (`../../Downloads/wolfity/servo/components/servo`) с фичами `media-source` (GStreamer + MSE), `default_web_features`, `multiprocess`, `js_jit` и др.; Stylo подключён через `[patch]` на локальный патченый клон (`../../Downloads/wolfity/stylo`). Для сборки нужен GStreamer SDK 1.28.10: `PATH` с `gst\bin`, `PKG_CONFIG_PATH=gst\lib\pkgconfig`.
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
  src/controls.rs              элементы форм страницы: <select>, alert/confirm/prompt, контекстное меню
  src/compat.rs                user scripts совместимости (заглушка Web Animations для React-сайтов вроде GitHub) и поиск по странице (__wwFind)
  src/favicons.rs              быстрые ссылки, загрузка/кэш favicon и обои стартовой страницы
  src/store.rs                 история, закладки и журнал загрузок (JSON в профиле), подсказки для омнибокса
  src/settings.rs              настройки (поисковик, домашняя страница) в settings.json
  src/download.rs              фоновые загрузки ссылок/картинок (WinHTTP) с прогрессом и отменой
  src/timeutil.rs              локальное время и форматирование дат/размеров для страниц истории и загрузок
  src/filedialog.rs            нативные диалоги Windows: выбор файла (GetOpenFileNameW), сохранение (GetSaveFileNameW), открытие/показ в папке
benchmarks/                    замеры Firefox и Servo
tools/                         скрипты замеров/скриншотов/перемещения окна, import-firefox.py и public_domains.txt
logo/                          логотип и иконки
assets/wallpaper/              обои стартовой страницы (картина, public domain) + CREDITS.md
PLAN.md                        план развития
```

## Контрибьюторы

- **artemidiu228-glitch** — автор проекта: идея, тестирование, обратная связь.
- **DeepSeek** — ИИ-ассистент: код оболочки (chrome на egui, вкладки и сессия, поиск по странице, история и закладки, настройки, совместимость с сайтами), сборка и тесты.
- **Heion** ([Goddv/Heion](https://github.com/Goddv/Heion), MPL-2.0) — открытый браузер на Servo: из него взяты патчи движка (MSE/GStreamer, `document.all`, inline-SVG, `:has()`, `-webkit-box`/`line-clamp`, `background-clip: text`, счётчики, IndexedDB и др.), патчи Stylo и патч GStreamer MSE для Windows.

## Дальше (этап 1)

- [x] выгрузка фоновых вкладок (главный рычаг по RAM при 10+ вкладках), перетаскивание вкладок, меню вкладки, Ctrl+Shift+T, восстановление сессии при запуске;
- [x] поиск по странице (Ctrl+F), история и закладки с подсказками в омнибоксе, «Библиотека» в стиле Firefox (`waterwolf://history`, `waterwolf://downloads`, `waterwolf://bookmarks`) и загрузки ссылок/изображений со страницей загрузок и журналом `downloads.json`;
- [x] настройки: страница `waterwolf://settings` — поисковик (DuckDuckGo / Google / Bing / свой шаблон) и домашняя страница; тема — пока только тёмная;
- [x] контекстное меню страницы, диалоги (`<select>`, alert/confirm/prompt), выбор файла (`<input type=file>`), выбор цвета (`<input type=color>`), полноэкранный режим по запросу страницы; HTTP-авторизация и тултипы — пока нет;
- [x] LTO-сборка (`lto = "thin"`, `codegen-units = 1`, `strip = true` в `[profile.release]`);
- [x] сборка с GStreamer 1.28.10 и MSE (видео/аудио, YouTube): `media-source`, патч GStreamer MSE от Heion (`gstmse`/`gstplay`), плагины и DLL рядом с exe; замеры против Firefox — ещё впереди;
- [x] перенос профиля Firefox (`tools/import-firefox.py`): история, закладки, cookies, localStorage, быстрые ссылки, иконки и открытые вкладки; патч Servo `movementX/movementY` для drag-капчи.

Проверено на патченом движке (2026-12-29): YouTube открывается и играет видео через MSE + GStreamer (кадры меняются, страница рендерится как в обычном браузере); результаты Google отображаются нормально (вёрстка на `@container`-запросах работает); TikTok открывает ленту; история показывает favicon сайтов. Скриншоты: `shots/waterwolf-youtube.png`, `shots/waterwolf-google.png`, `shots/waterwolf-tiktok.png`.

Известные ограничения движка: нет DRM (Widevine/Netflix и подобные), кодеки — те, что есть в плагинах GStreamer (VP9/AV1/Opus/Theora/Vorbis/FFmpeg-плагин `gstlibav`); HTTP-авторизация и тултипы пока не сделаны; только тёмная тема.
