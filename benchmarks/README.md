# Waterwolf benchmarks

## Что уже измерено

- `baseline.md` и `baseline-firefox.json` — ручной baseline Firefox на этой машине (Ryzen 5 5600X, 16 ГБ RAM, Windows 10).
- `waterwolf-start*.json`, `waterwolf-idle-lazy.json`, `waterwolf-lto-*.json` — замеры старта и памяти Waterwolf (0.6.0–0.6.2): старт окна ~0,35 с, первый кадр ~1,9 с; стартовая страница ~184 МБ, 1 вкладка ~302 МБ, 3 вкладки ~351 МБ после trim против ~846 МБ у Firefox с теми же 3 вкладками.
- `measure-firefox.ps1` — скрипт замера Firefox.

## Что ещё не автоматизировано

- Speedometer 3, JetStream 2.2, MotionMark 1.3 и загрузка топ-100 сайтов требуют внешних страниц/сети и запускаются вручную; готового CI-гейта по регрессии > 5% пока нет (в CI есть unit-тесты и release-сборка).
- Отдельного `about:memory`-дэшборда по процессам не было — добавлен в 0.7.0 (`waterwolf://memory`), но исторические замеры в JSON сняты старым способом (через `Get-Process`/`WATERWOLF_DEBUG_MEMORY`).

## Как повторить замеры

1. Собрать `cargo build --release`.
2. Запустить `tools/`-скрипты или `benchmarks/measure-firefox.ps1` для Firefox.
3. Зафиксировать результаты в `benchmarks/baseline.md` / отчёте релиза.
