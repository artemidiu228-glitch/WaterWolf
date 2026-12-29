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
