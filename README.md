# Waterwolf

Личный браузер в стиле Firefox: лёгкая оболочка на Rust + egui, страницы — в WebView2 (Chromium Edge). Только для себя: без телеметрии, синхронизации и автообновлений.

![логотип](logo/waterwolf-logo.png)

## Что уже есть

- **Движок WebView2 (Chromium Edge 159)** — сайты, видео и звук, DRM, аппаратное декодирование и современный JS работают как в Edge; WebView2 Runtime уже есть в Windows 10/11. Страницы — нативные дочерние окна WebView2 под прозрачной поверхностью egui/wgpu (`present_above_child_windows`), поэтому вся оболочка, вкладки, меню и поиск рисуются поверх страницы, а сама страница получает нативный ввод Chromium.
- **Оболочка на `egui 0.38` + `winit 0.30` + `wgpu`**:
  - окно без системной рамки, как в Firefox: вкладки в заголовке (favicon, заголовок, закрытие, «+», средний клик закрывает, Ctrl+T/W/Tab/1–9), перетаскивание вкладок, правый клик по вкладке (дублировать, выгрузить из памяти, закрыть, закрыть другие), Ctrl+Shift+T, перетаскивание окна, двойной клик — развернуть, свои кнопки окна, изменение размера за края;
  - **компактные вертикальные вкладки как в Firefox** (включаются в настройках или в меню-волке): узкая панель 200 px, плотные однострочные вкладки 28 px, favicon, крестик у активной/при наведении, перетаскивание, правый клик, «+» в шапке;
  - сессия в `%LOCALAPPDATA%\Waterwolf\session.json`: при запуске без URL вкладки восстанавливаются (активная загружается сразу, остальные — выгруженными, с заголовками);
  - панель навигации: назад / вперёд / обновить-стоп / домой, омнибокс (URL или поиск, Ctrl+L / Alt+D, читаемый вывод не-ASCII адресов), звёздочка закладки (Ctrl+D), кнопка-волк с меню, громкость (mute + ползунок);
  - стартовая страница: логотип, поиск, быстрые ссылки с favicon сайтов (кэш в `favicons/`), обои — картина «Одинокий волк» (public domain, `assets/wallpaper/wolves.jpg`);
  - **поиск по странице Ctrl+F**: панель со счётчиком «N из M», ↑/↓/×, Enter / Shift+Enter, Esc; совпадение выделяется и подсвечивается рамкой, прокручивается в центр (включая вложенные скроллы); в Chromium исправлен старый баг Servo с жёлтой подсветкой всей вкладки;
  - история и закладки: `history.json`, `bookmarks.json`, подсказки в омнибоксе (★/часики, ↑/↓/Enter), «Библиотека» в духе Firefox: `waterwolf://history` (Ctrl+H), `waterwolf://downloads` (Ctrl+J), `waterwolf://bookmarks` (Ctrl+Shift+O) — группировка по датам, поиск, удаление, виртуализация больших списков;
  - **загрузки**: нативные загрузки WebView2 отслеживаются (старт, прогресс, завершение/ошибка, отмена) и попадают в `downloads.json` и `waterwolf://downloads`; настраиваемая папка загрузок и режим «Спрашивать, куда сохранять» (диалог Windows); старые загрузки «Сохранить ссылку как…» / «Сохранить изображение как…» остались;
  - **favicon вкладок**: `GetFavicon` после загрузки страницы (PNG) + событие `FaviconChanged`, иконки также кэшируются для стартовой;
  - **мышь**: боковые кнопки XBUTTON1/2 — назад/вперёд (нативно в WebView2 + raw input для winit), Alt+←/→, Ctrl+±/0 (масштаб), F11 — полный экран;
  - контекстное меню, `<select>`, `alert/confirm/prompt`, выбор файла, выбор цвета, `target=_blank` / `window.open` (по умолчанию в текущей вкладке, как `browser.link.open_newwindow=1` в Firefox; отключается), полноэкранный режим по запросу страницы (`requestFullscreen`), статусная строка ссылки;
  - тёмная тема «сталь + ледяной синий» из логотипа, встроенные шрифты **Golos Text** + **Unbounded**.
- **Настройки `waterwolf://settings`** (двухколоночная страница с карточками, `settings.json`):
  - поиск: DuckDuckGo / Google / Bing / свой шаблон с `%s`; домашняя страница для кнопки «Домой»;
  - вкладки: вертикальная панель как в Firefox, ссылки в текущей вкладке, восстановление сессии;
  - страница: масштаб по умолчанию 50–200%, JavaScript, контекстное меню страниц, автозаполнение форм, сохранение паролей;
  - приватность: защита от отслеживания (выкл / базовый / сбалансированный / строгий), очистка данных сайтов при выходе, кнопка «Очистить данные сайтов» (cookies, localStorage, IndexedDB, кэш, service workers);
  - звук: общая громкость браузера;
  - загрузки: папка загрузок, «Спрашивать, куда сохранять»;
  - производительность: бюджет памяти 384 МБ / 512 МБ (по умолчанию) / 768 МБ / 1 ГБ / 2 ГБ / без ограничения — при превышении неактивные вкладки выгружаются из RAM и восстанавливаются при выборе;
  - перенос из Firefox (статус + кнопка повторного импорта), данные и история, о браузере.
- **Перенос профиля Firefox**:
  - **cookies и localStorage теперь переносятся самим Waterwolf при первом запуске** (и по кнопке в настройках) прямо в профиль WebView2: cookies — через `ICoreWebView2CookieManager` (домены, пути, HttpOnly, Secure, SameSite, срок), localStorage — через CDP `DOMStorage.setDOMStorageItem` по каждому origin (значения Snappy распаковываются). Служебная скрытая страница обходит 192 origin за ~13–15 с, не трогая сеть (синтетический HTML через `WebResourceRequested`). Партиционированные cookies (472 шт.) и fingerprint-bound cookies вроде `_waftokenid`/`cf_clearance` пропускаются; прогресс и итог пишутся в `WebView2\waterwolf-firefox-import.json`.
  - `python tools/import-firefox.py` переносит остальное в JSON-профиль Waterwolf: историю (до 50 000 записей), закладки, быстрые ссылки, поисковик/домашнюю страницу, иконки и вкладки сессии; cookies/localStorage скрипт больше не трогает. Скрипт сам выбирает свежий живой профиль Firefox из `%APPDATA%\Mozilla\Firefox\Profiles` (fallback — копия в `Firefox\Profiles`), есть `--dry-run`, `--force-session` и резервные копии `backup-firefox-<дата>/`.
- **Звук и видео**: нативный Chromium-плеер (YouTube, YouTube Shorts, TikTok работают со звуком, управлением и ползунками громкости); общий ползунок громкости Waterwolf применяется к `<video>`/`<audio>` через user-script (`__wwSetVolume`).
- **Скорость и память**: GUI-subsystem, старт окна ~0,35 с, первый кадр ~1,9 с; общий WebView2 environment на все вкладки; idle-trim рабочего набора; выгрузка неактивных вкладок по бюджету памяти. Замеры на этой машине: стартовая страница без страниц ~184 МБ, 1 вкладка ~302 МБ после trim (472 МБ до), 3 вкладки ~351 МБ после trim (522 МБ до) против **846 МБ у Firefox с теми же 3 вкладками**. Размер `waterwolf.exe` — ~19 МБ (WebView2 Runtime используется системный, GStreamer/Servo DLL больше не нужны).
- Отладочные переменные: `WATERWOLF_TIMING=1` (фазы старта), `WATERWOLF_DEBUG_WEB=1` (события WebView2/размещение), `WATERWOLF_DEBUG_JS=1` (консоль страниц), `WATERWOLF_FPS_LOG=1` (fps/видео раз в секунду), `WATERWOLF_DEBUG_MEMORY=1` (память процесса и WebView2), `WATERWOLF_MEMORY_BUDGET_MB=N` (переопределить бюджет), `WATERWOLF_AUTOCLOSE_MS=N` (автозакрытие для тестов), `WATERWOLF_FIREFOX_PROFILE=PATH` (явный профиль Firefox для импорта).

## Сборка и запуск

```powershell
cd C:\Users\degradant\Documents\wolfity
$env:PATH = "$HOME\.cargo\bin;$env:PATH"
cargo build --release
& ..\..\Downloads\wolfity\servo\target\release\waterwolf.exe
# или сразу с сайтом:
& ..\..\Downloads\wolfity\servo\target\release\waterwolf.exe https://en.wikipedia.org/wiki/Wolf
# открыть на втором мониторе (и развёрнутым):
& ..\..\Downloads\wolfity\servo\target\release\waterwolf.exe --monitor 2 --maximized
```

Аргументы: `--monitor N` (1 — основной монитор, 2 — второй и т. д.), `--maximized`, остальные аргументы — URL (каждый в своей вкладке).

Нюансы окружения:

- `.cargo/config.toml` направляет `target-dir` в `~/Downloads/wolfity/servo/target`, поэтому `waterwolf.exe` появляется там; для работы нужен установленный **WebView2 Runtime** (в Windows 11 и обновлённой Windows 10 он уже есть). Рядом с exe больше не нужны DLL Servo/GStreamer.
- Профиль (настройки, история, закладки, сессия, favicons, `WebView2\EBWebView`) лежит в `%LOCALAPPDATA%\Waterwolf`.
- Импорт Firefox при первом запуске занимает ~13–15 с в фоне (cookies доступны сразу, localStorage дописывается по origin); повторно — кнопкой в настройках.

## Структура

```
Cargo.toml                     воркспейс
crates/waterwolf-app/            приложение (бинарь waterwolf)
  src/main.rs                  точка входа
  src/app.rs                   eframe-цикл, окно, ввод, шорткаты, clear-on-exit
  src/engine.rs                вкладки, WebView2-страницы, действия, сессия, память, импорт Firefox
  src/webview.rs               WebView2: создание страниц, события, размещение под egui, CDP, cookies, загрузки, favicon
  src/ui.rs                    Firefox-подобный chrome на egui (вкладки, омнибокс, стартовая, библиотека, настройки)
  src/theme.rs                 палитра и шрифты Waterwolf
  src/assets.rs                встроенный логотип (logo/png/*.png)
  src/compat.rs                user scripts: громкость, target=_blank, поиск по странице, FPS-лог
  src/firefox_import.rs        импорт cookies/localStorage из Firefox в WebView2
  src/favicons.rs              быстрые ссылки, кэш favicon и обои стартовой страницы
  src/store.rs                 история, закладки и журнал загрузок (JSON в профиле), подсказки омнибокса
  src/settings.rs              настройки в settings.json
  src/download.rs              фоновая загрузка ссылок/картинок (WinHTTP) с прогрессом и отменой
  src/timeutil.rs              локальное время и форматирование дат/размеров
  src/filedialog.rs            нативные диалоги Windows: выбор файла, сохранение, открытие/показ в папке
  src/controls.rs              заглушка (нативные элементы форм теперь у Chromium)
benchmarks/                    замеры Firefox и Waterwolf
tools/                         скрипты замеров/скриншотов/ввода, import-firefox.py
logo/                          логотип и иконки
assets/wallpaper/              обои стартовой страницы (public domain) + CREDITS.md
QUEUE.md                       очередь задач и статусы
PLAN.md                        план развития (история + обновление 0.6.0)
```

## Контрибьюторы

- **artemidiu228-glitch** — автор проекта: идея, тестирование, обратная связь.
- **DeepSeek** — ИИ-ассистент: код оболочки и интеграции WebView2, импорт Firefox, настройки, сборка и тесты.

## Дальше

- [ ] UI добавления/редактирования/удаления быстрых ссылок на стартовой (отложено по просьбе пользователя).
- [ ] Светлая тема и тонкая настройка шрифтов/языков страниц.
- [ ] Расширенное управление историей (срок хранения, очистка при выходе) и паролями.
- [ ] Публикация обновлений и автообновление не планируются (личный браузер).
