# Waterwolf — логотип

Логотип браузера Waterwolf: серый волк с голубым глазом обвивает синий земной шар.

## Файлы

| Файл | Что это |
| --- | --- |
| `waterwolf-logo.png` | Исходный логотип, 256×256, прозрачный фон |
| `favicon.ico` | Фавиконка, 4 размера: 16, 32, 48, 64 |
| `png/waterwolf-{16,32,48,64,128,256}.png` | Логотип в нужном размере, прозрачный фон |
| `preview.html` | Страница-превью: логотип на тёмном/светлом фоне, размеры, макет вкладки, палитра |

## Палитра

| Цвет | Где используется |
| --- | --- |
| `#d5deeb` → `#a7a8a7` → `#696969` → `#1c1f24` | Мех волка: от светлого к тёмному и контуру |
| `#00c8ff` → `#0054da` → `#0052a9` → `#001341` | Глобус: от циана до глубокого синего |
| `#209fd8` | Глаз |

## Как пересобрать PNG и ICO

Нужны Windows и PowerShell (`System.Drawing`).

```powershell
# PNG нужного размера из исходника
powershell -ExecutionPolicy Bypass -File resize.ps1 -In "waterwolf-logo.png" -Out "png/waterwolf-64.png" -Size 64

# Фавиконка из PNG
powershell -ExecutionPolicy Bypass -File make-ico.ps1 -Out "favicon.ico" -Pngs "png/waterwolf-16.png,png/waterwolf-32.png,png/waterwolf-48.png,png/waterwolf-64.png"
```

## Где использовать

- **Favicon сайта/браузера**: `favicon.ico` или `png/waterwolf-32.png` / `png/waterwolf-48.png`.
- **Иконка приложения**: `png/waterwolf-256.png` (или `waterwolf-logo.png`).
- **Логотип в интерфейсе**: `png/waterwolf-128.png` / `png/waterwolf-256.png`.
