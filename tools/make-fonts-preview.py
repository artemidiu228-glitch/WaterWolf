#!/usr/bin/env python3
"""Build docs/fonts-preview.html: three Waterwolf typography pairings rendered as UI mockups.

Fonts are subset (Cyrillic + Latin + punctuation) and embedded as base64 so the
file is fully self-contained.
"""
import base64
import pathlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
SUBSET = ROOT / "assets" / "fonts" / "subset"
OUT = ROOT / "docs" / "fonts-preview.html"

CYR_LOWER = "абвгдеёжзийклмнопрстуфхцчшщъыьэюя"
CYR_UPPER = CYR_LOWER.upper()


def b64(path: pathlib.Path) -> str:
    return base64.b64encode(path.read_bytes()).decode("ascii")


def font_face(family: str, file: str, weight: int) -> str:
    data = b64(SUBSET / file)
    return (
        f'@font-face {{ font-family: "{family}"; src: url(data:font/ttf;base64,{data}) '
        f'format("truetype"); font-weight: {weight}; font-style: normal; font-display: block; }}'
    )


PAIRINGS = [
    {
        "id": "a",
        "badge": "A",
        "title": "Golos Text + Unbounded",
        "tag": "применён сейчас",
        "accent": True,
        "desc": "Golos Text — гуманистический гротеск, нарисованный под кириллицу: широкие открытые формы, спокойный ритм в мелком кегле. Unbounded — выразительный геометрический дисплейный шрифт для слова Waterwolf: узнаваемый, «характерный» силуэт.",
        "ui": "golos",
        "display": "unbounded",
        "faces": [
            ("golos", "GolosText-Regular.ttf", 400),
            ("golos", "GolosText-Medium.ttf", 500),
            ("golos", "GolosText-SemiBold.ttf", 600),
            ("unbounded", "Unbounded-SemiBold.ttf", 600),
            ("unbounded", "Unbounded-Bold.ttf", 700),
        ],
        "display_weight": 600,
    },
    {
        "id": "b",
        "badge": "B",
        "title": "Inter + Montserrat",
        "tag": "строгая классика",
        "accent": False,
        "desc": "Inter — самый нейтральный интерфейсный шрифт современности: максимальная читаемость, ноль лишних эмоций. Montserrat — плотный геометрический гротеск с широкими прописными: слово Waterwolf звучит уверенно и «плотно».",
        "ui": "inter",
        "display": "montserrat",
        "faces": [
            ("inter", "Inter-Regular.ttf", 400),
            ("inter", "Inter-Medium.ttf", 500),
            ("inter", "Inter-SemiBold.ttf", 600),
            ("montserrat", "Montserrat-SemiBold.ttf", 600),
            ("montserrat", "Montserrat-Bold.ttf", 700),
        ],
        "display_weight": 600,
    },
    {
        "id": "c",
        "badge": "C",
        "title": "Onest + Playfair Display",
        "tag": "премиальный контраст",
        "accent": False,
        "desc": "Onest — мягкий современный гротеск с чуть скруглёнными формами. Playfair Display — элегантная антиква с высоким контрастом штрихов: Waterwolf выглядит как журнальный логотип, «дорого» и необычно для браузера.",
        "ui": "onest",
        "display": "playfair",
        "faces": [
            ("onest", "Onest-Regular.ttf", 400),
            ("onest", "Onest-Medium.ttf", 500),
            ("onest", "Onest-SemiBold.ttf", 600),
            ("playfair", "PlayfairDisplay-Medium.ttf", 500),
            ("playfair", "PlayfairDisplay-Bold.ttf", 700),
        ],
        "display_weight": 500,
    },
]

ICON_BACK = '<svg viewBox="0 0 20 20" width="18" height="18"><path d="M14 10H4m0 0 5-5m-5 5 5 5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg>'
ICON_FWD = '<svg viewBox="0 0 20 20" width="18" height="18"><path d="M6 10h10m0 0-5-5m5 5-5 5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg>'
ICON_RELOAD = '<svg viewBox="0 0 20 20" width="18" height="18"><path d="M15.5 10a5.5 5.5 0 1 1-1.6-3.9M15.6 3.4v3.2h-3.2" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg>'
ICON_HOME = '<svg viewBox="0 0 20 20" width="18" height="18"><path d="M3 10.2 10 4l7 6.2M5 9v6.5h10V9" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>'
ICON_SEARCH = '<svg viewBox="0 0 20 20" width="16" height="16"><circle cx="8.6" cy="8.6" r="4.6" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="m12.2 12.2 3.6 3.6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg>'
ICON_GLOBE = '<svg viewBox="0 0 20 20" width="15" height="15"><circle cx="10" cy="10" r="6.2" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M3.8 10h12.4M10 3.8c3 3.4 3 8.9 0 12.4-3-3.5-3-9 0-12.4Z" fill="none" stroke="currentColor" stroke-width="1.2"/></svg>'
ICON_X = '<svg viewBox="0 0 20 20" width="14" height="14"><path d="m5.5 5.5 9 9m0-9-9 9" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg>'
ICON_PLUS = '<svg viewBox="0 0 20 20" width="16" height="16"><path d="M10 4v12M4 10h12" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg>'
ICON_MIN = '<svg viewBox="0 0 20 20" width="14" height="14"><path d="M5 10h10" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/></svg>'
ICON_MAX = '<svg viewBox="0 0 20 20" width="14" height="14"><rect x="5.2" y="5.2" width="9.6" height="9.6" fill="none" stroke="currentColor" stroke-width="1.2"/></svg>'
ICON_CLOSE = '<svg viewBox="0 0 20 20" width="14" height="14"><path d="m5.2 5.2 9.6 9.6m0-9.6-9.6 9.6" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/></svg>'


def card(p: dict, logo: str) -> str:
    ui = p["ui"]
    disp = p["display"]
    accent_badge = (
        "background:linear-gradient(135deg,#1f6fd1,#4da8ff);color:#fff;border:none"
        if p["accent"]
        else "background:#1b2230;color:#9fb0cc;border:1px solid #2b3345"
    )
    tag = (
        '<span class="tag tag-on">применён в браузере</span>'
        if p["accent"]
        else f'<span class="tag">{p["tag"]}</span>'
    )
    tiles = [
        ("W", "Wikipedia", "#3d4a63"),
        ("Y", "YouTube", "#c03030"),
        ("G", "GitHub", "#3a4456"),
        ("H", "Habr", "#2f7db8"),
        ("R", "Reddit", "#d04822"),
        ("D", "DuckDuckGo", "#de5836"),
    ]
    tiles_html = "".join(
        f'<div class="tile"><div class="dot" style="background:{color}">{letter}</div><div class="tname">{name}</div></div>'
        for letter, name, color in tiles
    )
    cyr = " ".join(
        f"{CYR_UPPER[i]}{CYR_LOWER[i]}" for i in range(len(CYR_LOWER))
    )
    weights = "".join(
        f'<div class="wrow"><span class="wlabel">{label}</span><span style="font-weight:{weight}">Новая вкладка — Обновить — Поиск в Google</span></div>'
        for label, weight in (("Regular 400", 400), ("Medium 500", 500), ("SemiBold 600", 600))
    )
    return f"""
<section class="card" id="card-{p['id']}" style="--ui:'{ui}', 'Segoe UI', sans-serif; --display:'{disp}', '{ui}', sans-serif">
  <div class="card-head">
    <div class="badge" style="{accent_badge}">{p['badge']}</div>
    <div class="card-titles">
      <div class="card-title" style="font-family:var(--display);font-weight:{p['display_weight']}">{p['title']}</div>
      <div class="card-sub">{p['desc']}</div>
    </div>
    {tag}
  </div>

  <div class="mockup">
    <div class="m-titlebar">
      <div class="m-tab">
        <span class="m-globe">{ICON_GLOBE}</span>
        <span class="m-tabtitle">Новая вкладка</span>
        <span class="m-tabx">{ICON_X}</span>
      </div>
      <div class="m-plus">{ICON_PLUS}</div>
      <div class="m-drag"></div>
      <div class="m-winbtns">
        <div class="m-winbtn">{ICON_MIN}</div>
        <div class="m-winbtn">{ICON_MAX}</div>
        <div class="m-winbtn">{ICON_CLOSE}</div>
      </div>
    </div>
    <div class="m-toolbar">
      <div class="m-nav">{ICON_BACK}{ICON_FWD}{ICON_RELOAD}{ICON_HOME}</div>
      <div class="m-omni"><span class="m-omni-ic">{ICON_SEARCH}</span><span class="m-omni-text">Поиск в Google или введите адрес</span></div>
      <img class="m-wolf" src="data:image/png;base64,{logo}" alt="">
    </div>
    <div class="m-content">
      <img class="m-logo" src="data:image/png;base64,{logo}" alt="">
      <div class="m-wordmark" style="font-weight:{p['display_weight']}">Waterwolf</div>
      <div class="m-search"><span class="m-search-ic">{ICON_SEARCH}</span><span class="m-search-text">Поиск или введите адрес</span></div>
      <div class="m-tiles">{tiles_html}</div>
      <div class="m-footer">Waterwolf 0.1 · движок Servo · Rust</div>
      <div class="m-menu">
        <div class="m-mi"><span>Новая вкладка</span><kbd>Ctrl+T</kbd></div>
        <div class="m-mi"><span>Обновить</span><kbd>F5</kbd></div>
        <div class="m-mi"><span>Назад</span><kbd>Alt+←</kbd></div>
        <div class="m-mi"><span>Вперёд</span><kbd>Alt+→</kbd></div>
        <div class="m-sep"></div>
        <div class="m-mi"><span>О Waterwolf</span></div>
        <div class="m-mi"><span>Выход</span></div>
      </div>
    </div>
  </div>

  <div class="specimen">
    <div class="spec-label">Кириллица · интерфейсный шрифт {p['ui'].capitalize()} · 15 px</div>
    <div class="spec-cyr">{cyr}</div>
    <div class="spec-label">Латиница, цифры, знаки</div>
    <div class="spec-lat">Aa Bb Cc Dd Ee Ff Gg Hh Ii Jj Kk Ll Mm Nn Oo Pp Qq Rr Ss Tt Uu Vv Ww Xx Yy Zz · 0123456789 · № @ # &amp; «» — …</div>
    <div class="weights">{weights}</div>
    <div class="spec-label">Дисплейный шрифт · {p['display'].capitalize()}</div>
    <div class="spec-display" style="font-weight:{p['display_weight']}">Waterwolf <span class="spec-display-small">О Waterwolf · версия 0.1</span></div>
  </div>
</section>"""


CSS = """
* { box-sizing: border-box; }
html, body { margin: 0; padding: 0; }
body {
  background: radial-gradient(1200px 700px at 50% -10%, #18213a 0%, #0c1018 55%, #090c12 100%);
  color: #e8edf5;
  font-family: 'Segoe UI', system-ui, sans-serif;
  padding: 26px 30px 30px;
  -webkit-font-smoothing: antialiased;
}
.page { max-width: 1240px; margin: 0 auto; }
.top { display: flex; align-items: baseline; gap: 14px; margin: 0 2px 16px; }
.top h1 { font-size: 20px; font-weight: 600; margin: 0; letter-spacing: .1px; }
.top span { font-size: 13px; color: #939fb5; }
.card {
  background: #11151f;
  border: 1px solid #232b3c;
  border-radius: 16px;
  padding: 18px 20px 16px;
  margin-bottom: 18px;
  box-shadow: 0 18px 40px rgba(0,0,0,.35);
}
.card-head { display: flex; align-items: flex-start; gap: 12px; margin-bottom: 14px; }
.badge { width: 30px; height: 30px; border-radius: 9px; display: flex; align-items: center; justify-content: center; font-weight: 700; font-size: 15px; flex: none; }
.card-titles { flex: 1; min-width: 0; }
.card-title { font-size: 19px; color: #f2f5fb; letter-spacing: .2px; line-height: 1.15; }
.card-sub { font-size: 12.5px; line-height: 1.45; color: #8b97ad; margin-top: 5px; max-width: 880px; }
.tag { font-size: 11px; color: #9fb0cc; background: #1b2230; border: 1px solid #2b3345; padding: 4px 9px; border-radius: 999px; white-space: nowrap; margin-top: 3px; }
.tag-on { background: rgba(77,168,255,.14); border-color: rgba(77,168,255,.45); color: #8cc6ff; }

.mockup { border-radius: 12px; overflow: hidden; border: 1px solid #262e40; background: #12151d; font-family: var(--ui); position: relative; }
.m-titlebar { height: 40px; background: #12151d; display: flex; align-items: flex-end; padding-left: 8px; position: relative; }
.m-tab { height: 34px; width: 224px; background: #1d222e; border-radius: 9px 9px 0 0; display: flex; align-items: center; padding: 0 10px 0 12px; gap: 8px; color: #e8edf5; font-size: 12.5px; }
.m-globe { color: #939fb5; display: flex; }
.m-tabtitle { flex: 1; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.m-tabx { color: #939fb5; display: flex; }
.m-plus { width: 28px; height: 28px; margin: 0 0 3px 6px; display: flex; align-items: center; justify-content: center; color: #939fb5; }
.m-drag { flex: 1; align-self: stretch; }
.m-winbtns { display: flex; align-self: flex-start; height: 40px; }
.m-winbtn { width: 46px; height: 40px; display: flex; align-items: center; justify-content: center; color: #939fb5; }
.m-winbtn:last-child { color: #c6d0e2; }
.m-toolbar { height: 40px; background: #1d222e; display: flex; align-items: center; padding: 0 12px 0 10px; gap: 8px; }
.m-nav { display: flex; align-items: center; gap: 4px; color: #939fb5; }
.m-nav svg { margin: 0 5px; }
.m-omni { flex: 1; height: 32px; background: #121620; border: 1px solid #2b3345; border-radius: 8px; display: flex; align-items: center; padding: 0 12px; gap: 9px; color: #939fb5; font-size: 13.5px; }
.m-omni-ic { display: flex; color: #8b97ad; }
.m-omni-text { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.m-wolf { width: 28px; height: 28px; margin-left: 4px; }
.m-content { position: relative; height: 358px; background: linear-gradient(180deg, #0e121a 0%, #171e2c 100%); display: flex; flex-direction: column; align-items: center; }
.m-logo { width: 88px; height: 88px; margin-top: 26px; }
.m-wordmark { font-family: var(--display); font-size: 30px; color: #eef2f9; margin-top: 10px; letter-spacing: .2px; }
.m-search { width: 470px; height: 44px; border-radius: 22px; background: #121620; border: 1px solid #2b3345; display: flex; align-items: center; padding: 0 18px; gap: 10px; margin-top: 16px; color: #939fb5; font-size: 14.5px; }
.m-search-ic { display: flex; color: #8b97ad; }
.m-tiles { display: flex; gap: 26px; margin-top: 24px; }
.tile { width: 74px; display: flex; flex-direction: column; align-items: center; gap: 8px; }
.dot { width: 38px; height: 38px; border-radius: 50%; display: flex; align-items: center; justify-content: center; color: #fff; font-weight: 600; font-size: 15px; }
.tname { font-size: 11.5px; color: #8b97ad; }
.m-footer { position: absolute; bottom: 10px; left: 0; right: 0; text-align: center; font-size: 11px; color: #5f6b81; }
.m-menu { position: absolute; top: 8px; right: 10px; width: 236px; background: #1a1f2b; border: 1px solid #2b3345; border-radius: 10px; padding: 6px; box-shadow: 0 10px 26px rgba(0,0,0,.5); }
.m-mi { height: 29px; display: flex; align-items: center; justify-content: space-between; padding: 0 9px; border-radius: 6px; font-size: 12.5px; color: #e8edf5; }
.m-mi kbd { font-family: var(--ui); font-size: 11px; color: #626e84; }
.m-sep { height: 1px; background: #2b3345; margin: 4px 0; }

.specimen { margin-top: 14px; padding: 14px 16px 12px; background: #0d1118; border: 1px solid #1f2636; border-radius: 12px; }
.spec-label { font-family: 'Segoe UI', sans-serif; font-size: 10.5px; letter-spacing: .6px; text-transform: uppercase; color: #5f6b81; margin: 0 0 5px; }
.spec-cyr, .spec-lat { font-family: var(--ui); font-size: 15px; line-height: 1.5; color: #dfe6f2; word-spacing: 2px; margin-bottom: 12px; }
.spec-lat { color: #aab6cb; margin-bottom: 10px; }
.weights { display: flex; flex-direction: column; gap: 4px; margin-bottom: 12px; }
.wrow { display: flex; align-items: baseline; gap: 14px; font-family: var(--ui); font-size: 14.5px; color: #e8edf5; }
.wlabel { font-family: 'Segoe UI', sans-serif; font-size: 10.5px; color: #5f6b81; width: 84px; flex: none; }
.spec-display { font-family: var(--display); font-size: 34px; color: #f2f5fb; letter-spacing: .2px; }
.spec-display-small { font-size: 17px; color: #9aa7bd; margin-left: 14px; }
.foot { font-size: 12px; color: #626e84; margin: 4px 2px 0; line-height: 1.5; }
body.only .card { display: none; }
body.only .card.show { display: block; }
body.only .top, body.only .foot { display: none; }
body.only { padding: 14px; }
"""

SCRIPT = """
(function () {
  var hash = (location.hash || '').replace('#', '');
  if (hash.indexOf('card-') === 0) {
    document.body.classList.add('only');
    var el = document.getElementById(hash);
    if (el) el.classList.add('show');
  }
})();
"""


def main() -> None:
    logo = b64(ROOT / "logo" / "png" / "waterwolf-128.png")
    faces = []
    for p in PAIRINGS:
        for family, file, weight in p["faces"]:
            faces.append(font_face(family, file, weight))
    cards = "".join(card(p, logo) for p in PAIRINGS)
    html = f"""<!doctype html>
<html lang="ru">
<head>
<meta charset="utf-8">
<title>Waterwolf — шрифты</title>
<style>
{chr(10).join(faces)}
{CSS}
</style>
</head>
<body>
<div class="page">
  <div class="top">
    <h1>Waterwolf · типографика</h1>
    <span>три варианта шрифтовой пары — выберите, какой оставить</span>
  </div>
  {cards}
  <div class="foot">Шрифты уже вшиты в бинарник Waterwolf. Смена варианта — правка <code>crates/waterwolf-app/src/theme.rs</code> и пересборка (~15 секунд). Все пары поддерживают кириллицу и латиницу.</div>
</div>
<script>{SCRIPT}</script>
</body>
</html>
"""
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(html, encoding="utf-8")
    print(f"wrote {OUT} ({OUT.stat().st_size // 1024} KB)")


if __name__ == "__main__":
    main()
