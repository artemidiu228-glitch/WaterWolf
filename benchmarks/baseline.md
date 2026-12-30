# Baseline: Firefox на этой машине

- Машина: Windows x86_64, AMD Ryzen 5 5600X (6 ядер / 12 потоков), 16 ГБ RAM.
- Дата замера: 2026-12-29.
- Firefox: 162.0.2 (`C:\Program Files\Mozilla Firefox\firefox.exe`).
- Методика: `benchmarks/measure-firefox.ps1` — изолированный экземпляр с временным профилем (`-profile ... -no-remote`), чтобы не трогать рабочую сессию. Старт — время от запуска процесса до появления главного окна (`MainWindowHandle != 0`). RAM — сумма WorkingSet всех процессов этого экземпляра.

| Метрика | Значение |
| --- | --- |
| Холодный старт (новый профиль, до окна) | 2450 мс |
| Тёплый старт (тот же профиль) | 1104 мс |
| RAM в простое (1 about:blank, 5 процессов) | 520.9 МБ |
| 10 вкладок: RAM (24 процесса) | 2660.9 МБ |
| 10 вкладок: время до окна | 693 мс |

Сайты для 10 вкладок: example.com, en.wikipedia.org/wiki/Wolf, github.com/servo/servo, youtube.com, habr.com/ru, ya.ru, google.com, stackoverflow.com, reddit.com, duckduckgo.com.

Сырые данные: `benchmarks/baseline-firefox.json`.

# Servo (servoshell 0.9.0, release, `--media-stack dummy`)

- Сборка: `servo/servo` commit 09b3a8358, `./mach build --release --media-stack dummy -j 12`, MSVC 14.44 + LLVM 22.1, Rust 1.99.1. Бинарь `servoshell.exe` — 153 МБ.
- Методика: `tools/measure-servoshell.ps1` — старт процесса, время до появления главного окна (`MainWindowHandle != 0`), RAM — WorkingSet процесса после N секунд. Один процесс (single-process режим по умолчанию).

| Метрика | Значение |
| --- | --- |
| Старт до окна (example.com) | 223 мс |
| RAM на example.com (8 с) | 141.2 МБ |
| Старт до окна (Wikipedia Wolf) | 181 мс |
| RAM на Wikipedia Wolf (12 с) | 347.1 МБ |
| Тёплый старт (Wikipedia Wolf) | 193 мс |
| RAM на Wikipedia Wolf (15 с) | 305.4 МБ |

Сырые данные: `benchmarks/baseline-servoshell.json`, `benchmarks/baseline-servoshell-wiki.json`, `benchmarks/baseline-servoshell-wiki-warm.json`.
Скриншоты: `shots/servoshell-example.png`, `shots/servoshell-wiki.png`.

# Waterwolf 0.1 (оболочка egui 0.38 + встроенный Servo 0.9, release)

- Сборка: `cargo build --release` в `C:\Users\degradant\Documents\wolfity` с профилем `[profile.release] lto = "thin", codegen-units = 1, strip = true` (полная пересборка заняла 21 мин), бинарь `~/Downloads/wolfity/servo/target/release/waterwolf.exe` (140.9 МБ, GUI-subsystem: без окна консоли). До LTO бинарь был 151.2 МБ, старт — 315–322 мс.
- Методика: `tools/measure-waterwolf.ps1` — запуск процесса с `--monitor 2`, время до появления настоящего окна (заголовок содержит «Waterwolf», `IsWindowVisible`), RAM — сумма WorkingSet / Private по процессам после N секунд. Один процесс.
- Движок инициализируется лениво: стартовая страница рисуется без Servo, движок собирается при первом переходе на сайт (≈25 мс). Встроенные фазы старта можно посмотреть с `WATERWOLF_TIMING=1` (пишет в stderr).

| Метрика | Значение |
| --- | --- |
| Старт до окна: стартовая страница (3 замера, LTO + ленивый движок) | 255–266 мс (до LTO: 315–322 мс) |
| Первый кадр после окна | +~35 мс |
| RAM на стартовой странице (рабочий набор / commit) | 58.8–59.2 МБ / 86.2–86.6 МБ |
| Старт до окна: Wikipedia Wolf (аргумент командной строки) | 278 мс (до LTO: 323 мс) |
| RAM на Wikipedia Wolf (10 с) | 289.4 МБ / 431.3 МБ (до LTO: 313 / 456) |

Разбивка старта по фазам (внутри процесса, `WATERWOLF_TIMING=1`, мс от входа в `run()`, сборка с LTO): событийный цикл 26 → окно winit 32 → **контекст рендеринга surfman/ANGLE ~195** → make_current 20 → egui + шрифты 27 → показ окна 40 → первый кадр 36 → сборка Servo (при первом переходе) 25. До LTO: цикл 27 → окно 35 → контекст 230–260 → make_current 20 → egui 28–35 → показ окна 50 → первый кадр 38. Главная статья расходов — инициализация ANGLE/EGL (D3D11), она внутри движка; LTO срезала ~60 мс старта (в основном Rust-код surfman/winit/egui) и 10 МБ бинаря.

Для сравнения (Firefox): холодный старт 2450 мс, тёплый 1104 мс, простой 520.9 МБ, 10 вкладок 2660.9 МБ. Waterwolf на стартовой странице — ~320 мс до окна и ~58 МБ.

### Память: эксперименты и что включено

Эксперимент с `SetProcessWorkingSetSize(-1, -1)` (выгрузка рабочих страниц процесса на диск/в standby, `tools/ram-experiment.ps1 -Trim`):

| Состояние | До trim: WS / private WS / commit | После trim: WS / private WS / commit |
| --- | --- | --- |
| Стартовая страница | 59.3 / 20.0 / 86.3 МБ | 0.1 / 0.0 / 86.3 МБ |
| Wikipedia Wolf | 263.9 / 184.2 / 403.4 МБ | 72.8 / 60.8 / 400.5 МБ |

Commit (виртуальная память) не меняется — Windows вытесняет страницы в standby-список/файл подкачки на SSD, при обращении они возвращаются. Поэтому в браузер встроены:

- **авто-выгрузка фоновых вкладок** — WebView фоновой вкладки уничтожается (URL, заголовок, favicon сохраняются; вкладка в списке вкладок тускнеет), при активации перезагружается. Порог: не больше 3 загруженных вкладок (`WATERWOLF_MAX_LOADED_TABS`), плюс выгрузка фоновых старше 2 минут;
- **idle-trim рабочего набора** — через 8 с без ввода при неактивном/свёрнутом окне и через 45 с без ввода при активном окне (не во время загрузки страницы) вызывается `SetProcessWorkingSetSize(-1, -1)`;
- **дисковый HTTP-кэш Servo** включён (`%LOCALAPPDATA%\Waterwolf\cache`) — перезагрузка выгруженных вкладок и повторные заходы идут с SSD;
- движок создаётся лениво (стартовая страница без Servo).

Замеры (WorkingSet / private WS / commit, один процесс; Firefox для сравнения — 520.9 МБ простой, 2660.9 МБ 10 вкладок, 24 процесса):

| Сценарий | До trim | После idle-trim |
| --- | --- | --- |
| Стартовая страница | 57.6–59.1 / 20 / 86 МБ | ~0–1 МБ |
| Wikipedia Wolf (1 вкладка) | 264 / 184 / 403 МБ | 73 / 61 МБ |
| 5 вкладок, лимит 2 загруженных | 182 / 120 / 327 МБ | 20.6 / 11.1 МБ |
| 10 вкладок, лимит 3 загруженных | 184–190 / 127 / 357–359 МБ | 21–25 / 12–15 МБ |

Скриншот: `shots/waterwolf-tabs-unloaded.png` (3 вкладки: активная Wikipedia, `example.com` выгружена — заголовок тусклый, DuckDuckGo загружена).

Сырые данные: `benchmarks/waterwolf-lto-idle.json`, `benchmarks/waterwolf-lto-wiki.json`, `benchmarks/waterwolf-idle-lazy.json`, `benchmarks/waterwolf-wiki-lazy.json` (и более ранние `waterwolf-start.json`, `waterwolf-start2.json`, `waterwolf-wiki.json` — до ленивого движка, метрика по `MainWindowHandle`).
Скриншоты: `shots/waterwolf-start.png`, `shots/waterwolf-wiki.png`, `shots/waterwolf-test-search.png`, `shots/waterwolf-test-omnibox.png`, `shots/waterwolf-window.png`.

Проверено интерактивно (синтетический ввод, `tools/send-input.ps1`, с разрешения владельца): поиск со стартовой страницы (Google, «wikipedia wolf»), Ctrl+L → example.com → Enter, F11, Ctrl+T. Шорткаты работают по физическим клавишам (русская раскладка не ломает Ctrl+L/Ctrl+T).

Интерактивные тесты оболочки (2026-12-29, после переименования):
- клик по вкладке в шапке — переключение (найден и исправлен баг: паника `RefCell already borrowed` в `Action::ActivateTab`);
- клик по выгруженной вкладке (`example.com`) — перезагружается с дискового кэша, фоновая Wikipedia выгружается (тускнеет);
- кнопки окна: развернуть → `zoomed=True` (rect −1928,−8…8,1048), восстановить → 1600×1000 на (−1760,40);
- перетаскивание окна за пустую часть шапки: сдвиг на (+93,+93) при драге (+100,+100);
- двойной клик по шапке → развернуть;
- меню-волк → «О Waterwolf» → окно «О Waterwolf» → «Закрыть» (найден и исправлен баг: клики по пунктам меню проглатывались, т.к. меню закрывалось на нажатии);
- Ctrl+T → ввод «wolf» → Enter → Google «wolf - Поиск в Google»; клик по первой вкладке → возврат на стартовую.

Интерактивные тесты блока «вкладки и сессия» (2026-12-29, 3 вкладки: example.com, Wikipedia Wolf, DuckDuckGo, синтетический ввод на втором мониторе, состояние сверялось по `session.json` и скриншотам):
- правый клик по вкладке → контекстное меню (скриншот `shots/waterwolf-tab-menu.png`): у активной вкладки пункты «Дублировать вкладку», «Закрыть вкладку Ctrl+W», «Закрыть другие вкладки»; у фоновой загруженной добавляется «Выгрузить из памяти»; у выгруженной — снова без него;
- «Дублировать вкладку» → копия встаёт рядом справа и становится активной (4 вкладки, active=2);
- перетаскивание вкладки 1 в конец ленты → порядок в `session.json` стал `[Wikipedia, Wikipedia(копия), DuckDuckGo, Example Domain]`, активной осталась копия (active=1);
- Ctrl+W закрыл активную копию → 3 вкладки; Ctrl+Shift+T вернул её в конец и активировал (active=3);
- «Выгрузить из памяти» на фоновой Wikipedia: 3 вкладки остались, заголовок вкладки потускнел, WorkingSet 296.1 → 47.2 МБ; клик по выгруженной вкладке перезагрузил её с дискового кэша и активировал;
- «Закрыть другие вкладки» на активной → осталась одна вкладка; Ctrl+Shift+T вернул последнюю закрытую (DuckDuckGo) и активировал;
- выход через меню-волк → «Выход»: процесс завершился, сессия сохранена (4 вкладки, active=3); повторный запуск без URL восстановил все 4 вкладки: активная Wikipedia загрузилась сразу (favicon W), остальные выгружены (иконка-глобус, тусклые), клик по первой вкладке загрузил DuckDuckGo и активировал её (скриншот `shots/waterwolf-session-restore.png`).
- авто-выгрузка при 4 загруженных вкладках (лимит 3) срабатывает сразу: самая старая фоновая вкладка тускнеет и освобождает движок.

### Интерактивные тесты: формы, контекстное меню, favicon, DuckDuckGo (2026-12-29)

Проверено на сборке с включёнными CSS/DOM-возможностями Servo (см. `crates/waterwolf-app/src/app.rs`, `servo_factory`) и DuckDuckGo по умолчанию:

- **favicon быстрых ссылок**: при первом открытии стартовой страницы иконки 6 сайтов (duckduckgo.com, github.com, habr.com, ru.wikipedia.org, www.reddit.com, www.youtube.com) скачиваются по HTTP и кэшируются PNG 48×48 в `%LOCALAPPDATA%\Waterwolf\favicons\<host>.png`; на стартовой — светлая подложка 36×36 под иконкой 26×26, тёмный логотип GitHub теперь виден (скриншот `shots/waterwolf-start.png`);
- **поиск по умолчанию — DuckDuckGo**: ввод «wikipedia wolf» на стартовой странице → выдача DuckDuckGo отрисована полностью корректно (скриншот `shots/waterwolf-ddg.png`). Страница результатов Google в Servo 0.9 ломается: её новая вёрстка задаёт колонки `#rcnt` через `@container srp (min-width: …)`, а layout Servo 0.9 не умеет CSS container queries — сетка уезжает вправо, левая колонка накрывается фиксированным сайдбаром. Это ограничение движка, не оболочки;
- **`<select>`**: клик открывает тёмный список с ✓ у текущего пункта, выбор пункта меняет значение (проверено на «one → three»);
- **`alert` / `confirm` / `prompt`**: модальное окно с затемнением фона; `alert` — «OK», `confirm` — «Отмена»/«OK», `prompt` — поле с предзаполненным значением и подтверждением по Enter; для `alert`/`confirm` добавлено подтверждение по Enter (как в Firefox);
- **контекстное меню страницы** (правый клик): «Вырезать / Копировать / Вставить / Выделить всё / Назад / Вперёд / Обновить» (недоступные пункты приглушены); у ссылки — «Открыть в новой вкладке» и «Копировать ссылку»; «Обновить» перезагружает страницу, «Открыть в новой вкладке» открывает новую вкладку; ссылки `target=_blank` открываются в новой вкладке;
- **ввод текста в поля страницы**: работают и обычные клавиши, и Unicode-ввод (KEYEVENTF_UNICODE): в `keyutils.rs` добавлен fallback — если winit отдаёт `logical_key = Unidentified` с непустым `text`, клавиша транслируется как `Key::Character(text)`. Tab переводит фокус на следующее поле;
- **омнибокс**: Ctrl+L → «ru.wikipedia.org» → Enter открывает Википедию, в адресной строке показывается декодированный адрес `https://ru.wikipedia.org/wiki/Заглавная_страница` (функция `display_url` декодирует не-ASCII percent-последовательности, ASCII-экранирования вроде `%20` остаются);
- **кнопки Назад / Вперёд**: переход example.com → ru.wikipedia.org → «Назад» → example.com → «Вперёд» → ru.wikipedia.org (с подсказками «Назад (Alt+←)»); колесо мыши прокручивает страницу;
- **Enter в диалогах**: `alert` и `confirm` подтверждаются клавишей Enter (как в Firefox), Esc — отмена; проверено на `alert` — после Enter окно закрывается и страница снова доступна;
- **обои стартовой страницы**: картина «Одинокий волк» Альфреда Вереуш-Ковальского (public domain, `assets/wallpaper/wolves.jpg`, 1600×900, JPEG 300 КБ) рисуется под контентом с прозрачностью ~18% (`Color32::from_white_alpha(46)`), сверху и снизу растворяется градиентом в фон темы; JPEG декодируется в фоновом потоке (`wallpaper-decode`), поэтому первый кадр стартовой страницы не задерживается. Скриншот `shots/waterwolf-start.png`;
- **совместимость с GitHub**: главная github.com падала с `Minified React error #185` (Maximum update depth exceeded) — React-эффекты вызывали `Animation.play()`/`pause()`/`getAnimations()`, которых нет в минимальной реализации Web Animations в Servo 0.9, исключение уводило React в бесконечный цикл обновлений, и заголовок hero оставался скрытым (`data-can-animate-in="false"`). Добавлен user script (`crates/waterwolf-app/src/compat.rs`, подключается через `UserContentManager` во все WebView), который заполняет только отсутствующие члены `Animation`/`Element.getAnimations`/`Document.getAnimations`; после этого ошибок в консоли нет (`WATERWOLF_DEBUG_JS=1`), страница гидратируется (поиск в шапке открывает выпадающий список), а заголовок «Software still starts with you», форма подписки и маскот Mona появляются после прокрутки/клика. Отладочный лог консоли страницы включается переменной `WATERWOLF_DEBUG_JS=1` (пишет `js [Level] message` в stderr).

### Интерактивные тесты: поиск по странице, выбор файла, история и закладки (2026-12-29)

- **поиск по странице (Ctrl+F)** на тестовой странице `findtest.html`: панель вверху справа («wolf», счётчик «1/6», кнопки ↑ ↓ ×), первое совпадение выделено и видно; Enter → «2/6», подсвечено следующее совпадение; Esc закрывает панель и снимает выделение. Реализация: user script `__wwFind(query, dir)` в `compat.rs` (обход текстовых узлов `TreeWalker`, `Range` + `Selection`, прокрутка к совпадению) и `webview.evaluate_javascript` из оболочки; счётчик возвращается в UI (`Action::Find`). Скриншот `shots/waterwolf-find.png`;
- **выбор файла** (`<input type=file>`): клик по «Choose file» на `formtest.html` открывает нативный диалог Windows «Открытие» (процесс waterwolf), ввод пути к `findtest.html` + Enter → в поле появляется «Choose file findtest.html» (событие `change` доходит до страницы). Реализовано через `comdlg32!GetOpenFileNameW` (`filedialog.rs`, мультивыбор и фильтры `accept`), ответ странице — `FilePicker::select` + `submit()`. Скриншот `shots/waterwolf-file-picker.png`;
- **история и закладки**: Ctrl+D на example.com → звёздочка в омнибоксе становится синей, `bookmarks.json` = `[{"url":"https://example.com/","title":"Example Domain",…}]`; `history.json` пишет визит (`visits: 2` после повторного открытия); Ctrl+L + «exam» → выпадающий список подсказок (★ закладка, «Example Domain / https://example.com/»), ↓ выбирает строку, Enter открывает; повторный Ctrl+D снимает закладку (`bookmarks.json` → `[]`, звёздочка контурная); Ctrl+H → вкладка «История» (`waterwolf://history`) со строкой Example Domain, кнопкой «Очистить историю» и кликом по строке (переход на example.com); Ctrl+Shift+O → вкладка «Закладки» (`waterwolf://bookmarks`) со строкой, кнопкой удаления × и пустым состоянием. Скриншоты `shots/waterwolf-suggest.png`, `shots/waterwolf-history.png`, `shots/waterwolf-bookmarks.png`.

### Интерактивные тесты: настройки, выбор цвета, полный экран, обои и панель поиска (2026-12-29)

- **обои не заезжают на шапку**: картинка «cover» (1920×1080) выше области контента (1920×1000), рисовалась без клипа и на 40 px залезала на тулбар и полосу вкладок (в шапке были видны светлые пятна); отрисовка стартовой страницы теперь обрезается по `content_rect` (`ui.painter().with_clip_rect(rect)`), в шапке ровные цвета `BG_CHROME` (18,21,29) и `BG_TOOLBAR` (29,34,46), обои видны только в контенте;
- **настройки** `waterwolf://settings`: клик по строке поисковика переключает движок (DuckDuckGo → Google: `settings.json` = `{"search_template":"https://www.google.com/search?q=%s","search_name":"Google","homepage":""}`; обратно DuckDuckGo); поле домашней страницы: ввод `example.com` → «Сохранить» → `"homepage": "https://example.com"`, кнопка «Домой» на тулбаре открывает `https://example.com/`; пункт «Настройки» в меню-волке открывает страницу в текущей вкладке, поле заполнено, появляется кнопка «Сбросить». Скриншот `shots/waterwolf-settings.png`;
- **выбор цвета** `<input type=color>`: клик по цветному квадрату на `formtest.html` открывает встроенную палитру на egui (16 готовых цветов, превью с HEX, ползунки К/З/С, «ОК» / «Отмена»; клик мимо и Esc — отмена); «ОК» отправляет цвет странице — квадрат `<input type=color>` меняет цвет. Нативный `ChooseColorW` из comdlg32 сначала попробовали, но его диалог создавался невидимым (`IsWindowVisible=false`) и при этом блокировал цикл событий winit — от него отказались в пользу своей палитры;
- **полноэкранный режим**: `document.documentElement.requestFullscreen()` на тестовой странице `fstest.html` → окно переходит в borderless-полноэкранный режим на весь монитор (1920×1080, без рамки), панель вкладок и тулбар скрываются, страница занимает весь экран; F11 и Esc выходят из полноэкранного режима, окно возвращается развёрнутым. Найден и исправлен баг: из развёрнутого окна winit не снимал `WS_MAXIMIZE`, и клиентская область оставалась 1920×1040 вместо 1920×1080 — теперь перед входом в fullscreen окно восстанавливается (`set_maximized(false)`), при выходе разворачивается обратно, окно поднимается над панелью задач (`AlwaysOnTop`) и возвращается в обычный уровень при выходе;
- **панель поиска по странице**: текст («wolf», счётчик «1/6», «нет совпадений») и кнопки ↑ ↓ × выровнены по одной середине (раньше поле ввода было выше счётчика на ~5 px: `TextEdit` с `.frame(Frame::NONE)` игнорировал вертикальный margin и прижимался к верху строки; поле получило точный размер 210×26 через `add_sized`, счётчик рисуется `painter.galley` по центру строки 26 px, середина текста и кнопок — 112 px при середине панели 111.5 px).

### Интерактивные тесты: «Библиотека» в стиле Firefox и загрузки (2026-12-29)

- **страницы истории, закладок и загрузок переделаны под «Библиотеку» Firefox**: общий каркас — шапка с иконкой, названием и строкой поиска («Поиск в истории» / «Поиск в закладках» / «Поиск в загрузках», кнопка × для очистки), боковая панель «История / Загрузки / Закладки» с подсветкой активного раздела (клик переключает страницу в той же вкладке), список с favicon сайтов (из кэша `favicons\<host>.png`, при отсутствии — цветной кружок с буквой; до 32 фоновых запросов за сессию), строками «название + адрес без схемы», временем/датой справа и кнопкой × для удаления, статус-строка «N элементов» внизу. История группируется как в Firefox: «Сегодня», «Вчера», «Последние 7 дней», «Последние 30 дней», затем месяцы («Декабрь 2026»); у сегодняшних/вчерашних строк время ЧЧ:ММ, у старых — дата ДД.ММ.ГГГГ. Проверено на двух визитах (example.com, example.org): `waterwolf://history` (Ctrl+H) показывает обе строки в группе «Сегодня», поиск «example» фильтрует и пишет «2 элемента из 2 элементов», «Очистить историю» и × удаляют записи; `waterwolf://bookmarks` (Ctrl+Shift+O) показывает закладку с датой добавления; `waterwolf://downloads` (Ctrl+J) — пустое состояние «Нет загрузок» с подсказкой. Скриншоты `shots/waterwolf-history.png`, `shots/waterwolf-bookmarks.png`, `shots/waterwolf-downloads.png`;
- **загрузки ссылок и изображений**: в контекстном меню ссылки появился пункт «Сохранить ссылку как…», у картинки — «Сохранить изображение как…» (пункты добавляются оболочкой к пунктам Servo; меню получает `link_url`/`image_url` из `ContextMenu::element_info()`); выбор пункта открывает нативный диалог сохранения Windows (`comdlg32!GetSaveFileNameW`, стартовая папка — «Загрузки», имя файла берётся из URL), затем фоновая загрузка через WinHTTP (`src/download.rs`) с прогрессом и отменой, запись в `%LOCALAPPDATA%\Waterwolf\downloads.json`; на странице `waterwolf://downloads` — прогресс-бар «X МБ из Y МБ», «Отмена» у активных, «Открыть» (ShellExecuteW) и «В папке» (explorer /select) у завершённых, × убирает запись. В Servo 0.9 нет embedder-API загрузок, поэтому качает сама оболочка. Проверено end-to-end на `dltest.html`: правый клик по ссылке `https://example.com/` → «Сохранить ссылку как…» → диалог «Сохранение» открылся в папке «Загрузки» с именем `example.com` → OK → файл `%USERPROFILE%\Downloads\example.com` (577 байт) появился на диске, в `downloads.json` запись со `state: "done"`, `total: 577`, `received: 577`, на `waterwolf://downloads` (Ctrl+J) строка с favicon, именем файла, ссылкой `example.com/`, «Готово · 577 Б» и кнопками «В папке», «Открыть», ×, внизу «1 элемент»;
- **меню-волк**: добавлен пункт «Загрузки» (Ctrl+J) между «История» и «Закладки».

### Интерактивные тесты: переключение вкладок без перезагрузки (2026-12-29)

- **причина жалобы «вкладки перезапускаются при переключении»**: `auto_unload_tabs` выгружал фоновые вкладки старше 2 минут и всё, что сверх 3 загруженных (`DEFAULT_MAX_LOADED_TABS = 3`), поэтому при 4+ вкладках или после 2 минут в фоне возврат на вкладку пересоздавал webview и страница грузилась заново;
- **новая политика**: фоновые вкладки остаются загруженными сколько угодно долго и при любом количестве вкладок; выгрузка только когда рабочий набор процесса превышает бюджет (`DEFAULT_MEMORY_BUDGET_MB = 1024`, настраивается `WATERWOLF_MEMORY_BUDGET_MB`, `0` отключает) — тогда выгружаются самые старые фоновые вкладки, пока оценка памяти не опустится до бюджета; вручную — пункт «Выгрузить из памяти» в меню вкладки; `next_maintenance_deadline`/таймер 120 с убраны;
- **проверка**: 4 вкладки (`statetest.html`, example.com, example.org, dltest.html), в поле ввода на первой вкладке набрано `hello`, переход на 4-ю вкладку и возврат на 1-ю (Ctrl+4 → Ctrl+1) — поле сохранило `hello` и фокус, скриншоты до/после совпадают побайтно (`shots/b5-m1.png` == `shots/b5-m3.png`), в stderr `tab unloaded` — 0 событий; с `WATERWOLF_MEMORY_BUDGET_MB=1` (принудительно) выгрузка срабатывает (`tab unloaded` + `working set trimmed` после запуска и после каждого переключения); рабочий набор после idle-trim — ~124 МБ на 4 вкладки.

### Интерактивные тесты: ровный Ctrl+F, точка у крестика вкладки, поисковики без Яндекса (2026-12-29)

- **Ctrl+F**: текст в поле поиска был на ~5 px выше центра (замер по скриншоту: центр строки 24.5 против центра плашки 29.5). Причина — `ui.horizontal` в egui делает строку высотой `interact_size.y` (~18 px), а поле с `add_sized([210, 26])` центрировалось в этой 18-пиксельной строке, тогда как кнопки 26 px свисали вниз. Строка поиска теперь создаётся через `allocate_ui_with_layout(vec2(row_w, 26), Layout::left_to_right(Align::Center))`: центр текста 50.5 против центра плашки 51.5 (разница 1 px, в пределах округления шрифта), счётчик и кнопки на одной линии;
- **синяя точка у крестика вкладки**: это был индикатор загрузки фоновой вкладки (`circle_filled` в `draw_tab_strip` на `right()-10`), который рисовался прямо под крестиком при наведении на вкладку. Теперь точка показывается только когда крестик скрыт (`loading && !show_close`), при наведении её нет;
- **поисковики**: Яндекс убран из `SEARCH_ENGINES` (остались DuckDuckGo, Google, Bing + свой шаблон); если в старом `settings.json` был шаблон Яндекса, при загрузке он заменяется на DuckDuckGo. Проверено: на `waterwolf://settings` три движка, Яндекс отсутствует; `shots/waterwolf-find.png`, `shots/waterwolf-settings.png` обновлены.

### Медиа-блок: GStreamer 1.28.10 + MSE, патчи Heion, YouTube/Google/TikTok (2026-12-29)

- **GStreamer SDK**: официальный MSVC x86_64 1.28.10 (`gstreamer-1.0-msvc-x86_64-1.28.10.exe`, 531 583 336 байт, SHA-256 совпал), распакован портативно в `~/.capy/work/gst` (`/PORTABLE=1 /TYPE=devel`, 2.0 ГБ); `pkg-config` из SDK видит `gstreamer-1.0`, `gstreamer-mse-1.0`, `gstreamer-play-1.0` и др. версии 1.28.10;
- **MSE-плагин**: из Heion (`patches/gstreamer/1.28.10-media-source.patch`, 39 КБ) собран `scripts/windows/build-gstreamer-mse.ps1` с VS 2022 Build Tools + meson 1.9.1 + ninja 1.13.0 → `gstmse-1.0-0.dll` (126 464 Б) и `gstplay-1.0-0.dll` (122 368 Б) в `~/.capy/work/mse-build` (сборка ~100 с);
- **движок**: локальный клон Servo (`~/Downloads/wolfity/servo`, upstream main от 28.12.2026) обновлён диффом форка `Goddv/servo` main (146 коммитов: Media Source Extensions `mediasource.rs`/`sourcebuffer.rs`, `document.all`, перерисовка inline-SVG, `:has()`-инвалидация, `-webkit-box`/`line-clamp`, `background-clip: text`, CSS-счётчики, IndexedDB/Web Locks, Service Worker, фиксы медиа-плеера, `gstreamer_plugin_lists`), применены `patches/servo/media-duration.patch` и `media-source-duration.patch`; Stylo (rev `6eb34ea…`) склонирован в `~/Downloads/wolfity/stylo` и пропатчен 4 патчами Heion (container queries, `-webkit-box`/`line-clamp`, page color schemes, script animations), в `Cargo.toml` добавлен `[patch."https://github.com/servo/stylo"]`; в фичи servo добавлен `media-source` (`media-gstreamer` + `gstreamer-mse`);
- **префы оболочки** (`app.rs`): `dom_media_source_enabled`, `dom_serviceworker_enabled`, `dom_offscreen_canvas_enabled`, `dom_notification_enabled`, `dom_sanitizer_enabled`, `dom_worklet_enabled`, `dom_wakelock_enabled`, `dom_composition_event_enabled`, `dom_navigator_protocol_handlers_enabled`, `dom_visual_viewport_enabled`, `dom_allow_preloading_module_descendants`, `container_timing_enabled`, `largest_contentful_paint_enabled`, `layout_css_background_clip_text_enabled`, `layout_css_ellipse_corners_enabled`, `layout_css_has_selector_enabled`, `layout_css_masking_enabled`, `layout_css_svg_properties_enabled`, `layout_css_webkit_text_fill_color_enabled`, `mathml_core_enabled`;
- **сборка**: `cargo check` после обновления — чисто; полная релизная сборка (перекомпиляция Servo + GStreamer, LTO thin, codegen-units 1) — 29 мин (`22:46:44 → 23:15:44`), `waterwolf.exe` 151 668 736 Б (было 149 МБ);
- **комплект поставки рядом с exe**: 41 плагин GStreamer (`gstreamer_plugin_lists` common+windows + `gstmse`) и 50 библиотек (включая патченные `gstmse-1.0-0.dll`, `gstplay-1.0-0.dll`) — 52,7 МБ DLL; скрипт сборки комплекта `~/.capy/work/bundle-gst.ps1` (обходит импорты через `dumpbin /dependents`); в `target/release` и релизный архив кладутся все DLL из комплекта + `libEGL.dll`/`libGLESv2.dll`;
- **YouTube**: `https://www.youtube.com/watch?v=jNQXAC9IVRw` — страница отрисовалась полностью (шапка, плеер, рекомендации, субтитры), видео играло (на первом скриншоте 0:17, после клика — следующий кадр), stderr пуст, рабочий набор 527–534 МБ; `shots/waterwolf-youtube.png`;
- **Google**: `https://www.google.com/search?q=waterwolf+browser+test` — выдача отрисовалась нормально (вкладки «Все/Покупки/Видео…», AI-обзор, результаты, правая панель), 442 МБ; `shots/waterwolf-google.png`;
- **TikTok**: `https://www.tiktok.com/` → редирект на `/explore`, лента с превью, сайдбар, окно входа с «Пропустить» — всё на месте, 852 МБ вместе с предыдущими вкладками; `shots/waterwolf-tiktok.png`;
- **регрессия**: `statetest.html` — ввод текста в поле работает, Ctrl+F подсвечивает «test» и показывает «1/1», плашка ровная; `waterwolf://history` открывается и показывает favicon сайтов (YouTube, Google); стартовая страница — 78,5 МБ; ярлык на рабочем столе ведёт на `target\release\waterwolf.exe` (обновлён в 23:15, DLL синхронизированы).


---

## WebView2 (0.6.0), 30.12.2026

Машина: DESKTOP-4NI8DLR, Windows x86_64, WebView2 Runtime / Edge 159.0.4402.78. Замеры `GetProcessMemoryInfo` по дереву процессов (оболочка + все процессы WebView2), после idle-trim, если не указано иное.

| Сценарий | Waterwolf 0.6.0 | Firefox 159 (та же машина) |
| --- | --- | --- |
| Стартовая страница (0 страниц WebView2) | ~184 МБ | — |
| 1 вкладка (example.com) | ~302 МБ после trim (472 МБ до trim) | — |
| 3 вкладки (example.com, httpbin.org/html, httpbin.org/robots.txt) | ~351 МБ после trim (522 МБ до trim) | **846 МБ** (11 процессов) |
| Размер дистрибутива | `waterwolf.exe` ~19,4 МБ + системный WebView2 Runtime | — |
| Старт окна / первый кадр | ~0,35 с / ~1,9 с (`WATERWOLF_TIMING=1`) | — |

Проверено в 0.6.0:
- Импорт Firefox: cookies 1410/1886 (472 партиционированных, 4 fingerprint-bound пропущены), localStorage 192 origin / 2506 ключей, ~13,5 с; Roblox: 16 cookies, 49 ключей localStorage, `RBXASBlob` 6962 Б; Google/YouTube/TikTok cookies на месте; TikTok грузится и играет после пропуска `_waftokenid`.
- Медиа: YouTube `videos=1 playing=1 muted=0 v0vol=0.35`; YouTube Shorts — играет; TikTok `videos=2 playing=1`; локальное аудио — `playing`, `vol=0.35`, `paused=false`.
- Загрузки: локальный `test.zip` (307 314 Б) сохранён в заданную папку, `downloads.json` — `state: "done"`, `total/received: 307314`.
- Favicon: `GetFavicon` вернул PNG 425 Б для тестовой страницы, событие `Favicon` дошло до вкладки.
- Настройки: `default_zoom=1.25` → `devicePixelRatio=1.25`; `javascript_enabled=false` → inline-скрипт страницы не выполнился (`probe: none`); clear-on-exit → маркер удалил `EBWebView` при следующем старте; `download_folder` применён.
- Сессия: 2 вкладки сохранены, после перезапуска активная загружена, вторая восстановлена выгруженной; `target=_blank` при `open_new_in_current=true` открылся в текущей вкладке; Ctrl+D добавил закладку в `bookmarks.json`.
- Вертикальные вкладки: компактная панель 200 px, строки 28 px (скриншот `shot-settings` / `shot-zoom` в `~/.capy/work`, не коммитятся).
