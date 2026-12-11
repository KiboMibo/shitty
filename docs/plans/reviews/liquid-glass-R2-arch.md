# R2-arch — сверка реализации liquid-glass с зафиксированными решениями

Находок: 0 блок / 0 важн / 1 зам / 2 сущ

- **SHA:** `c80b66f660f23d64a91cc10c3f8546cd0ed5b159` (`master` на момент выдачи задачи;
  более новый `7c94f7b3` — только борд, код не тронут: `git diff c80b66f6 7c94f7b3 --stat`
  даёт один файл `docs/plans/state/liquid-glass-status.md`)
- **Дата:** 2026-12-11
- **Режим:** сверка реализации с архитектурой (скилл `coding-architect`), задача `R2-arch`
  плана `docs/plans/2026-09-05-liquid-glass.md`
- **Ветка ревью:** `arch/R2-liquid-glass` от `c80b66f6`, изолированный worktree
  `.qwen/worktrees/agent-general-purpose-ccff0362`. Код не правился; временные мутации
  откатаны, `git status` пуст, в коммит попадает только этот отчёт.
- **Предмет:** ТЕКУЩЕЕ состояние `master`, не дифф `T3`. Код волн пережил `T5`–`T11`,
  октябрьское «двухслойное окно» (`92dbc62d` и далее), редизайн сайдбара и stability-sync.
- **Машина:** macOS 27.2.1 (26B131), arm64, SDK по умолчанию 27.2, Apple clang 21.
- **Эталон:** `/tmp/lg-baseline-2026-12-11/` командира, снят на `c80b66f6`
  (`unit_tests OK: 1128`, `plt_unit_tests OK: 54`, набор режимом
  `./build -k test_suite test_suite_prod_parser`, 13 красных поимённо).

**Вердикт: зелёный.** Все решения §4 (A–E), контракты §5 и инварианты A1/A7/A8
соблюдены в текущем дереве; три легитимных пересмотра названы ниже с ссылками на борд.
A1/A8 доказаны мутацией с поимённым наблюдателем, пять гвардов — прямым запуском
и пробой каждый. Блокирующих и важных находок нет. Одна документная находка
(устаревшая строка контракта в плане) и две существовавшие, записанные в борде
до этого ревью, — на вердикт не влияют.

## База и итоговые прогоны (чистое дерево)

| Прогон | Команда | Результат |
|---|---|---|
| Сборка | `./build st pt --clear && ./build unit_tests pty_test_helper plt_unit_tests st_test pt_test toml_dump example` | `rc=0`, 352/352 |
| `unit_tests` | `SHITTY_PTY_TEST_HELPER=$PWD/.build/pty_test_helper .build/unit_tests < /dev/null` | **`OK: 1128`, `EXIT=0`** — эталон в точности; `148` не встретился (первая попытка) |
| `plt_unit_tests` | `.build/ext/plt/plt_unit_tests < /dev/null` | **`OK: 54`, `EXIT=0`** |
| Питоновский набор | `./build -k test_suite test_suite_prod_parser` | `rc=1` (унаследованные), **13 красных, `diff` с `reds.txt` эталона пуст** |
| Брендирование | `python3 tst/pretty_binary_branding.py .build/pt` / `.build/st` | `pt rc=0`, **`st rc=1`** — отрицательный контроль жив |
| Конфиги | `.build/toml_dump bin/st/shitty.toml`, `bin/pt/pretty.toml` | оба `rc=0` |
| Сторож чётности | `tst/test_config.py` с окружением из `build.py:1393-1401` (`SHITTY_TEST_FONTCONFIG=0`) | **`Ran 34, OK`**, включая `ExampleConfigParityTest` (`tst/test_config.py:137`) |

Поведенческий пробник (headless test-mode через `tst/harness.py`, скрипт
`/tmp/r2arch/probe_modes.py`, в репозиторий не входит):

| Проба | Результат |
|---|---|
| Дамп `-backgroundBlur off/blur/glass` | `background_blur='off'/'blur'/'glass'` — имя, не число |
| TOML-псевдонимы `true`/`false` | `'blur'`/`'off'` |
| Предупреждение при `-backgroundOpacity 100` | `off` — молчит; `blur` и `glass` — «nothing to show» |
| `FONT_STATE` при фиксированных 800×600, режимы `off`/`blur`/`glass` | сетка **побайтово одинакова**: `796×596` во всех трёх |
| Громкие отказы | `-backgroundBlur` без значения и `+backgroundBlur` — error с подсказкой «takes a value: off, blur or glass»; `-backgroundBlur nonsense` — «expected off, blur or glass» |

Оговорка пробника: headless-путь не создаёт Cocoa-окно, поэтому он доказывает
независимость **общего** пути геометрии `Composer` от режима подложки, а не
поведение живого окна. Cocoa-размещение доказано чтением (ниже) и пиксельно
измерено `T3`/`T4` на живом окне; визуальный осмотр — очередь `R2-qa`.

## Решение A — вариант A разведки: замена класса в существующей точке

**Выполнен.**

- Точка вставки не изменилась: `ext/plt/platform_cocoa.mm:1450` —
  `[frameView addSubview:backdrop positioned:NSWindowBelow relativeTo:view]`,
  где `frameView = view.superview` (`:1385`), `view` — `PltView`. План ссылался
  на `:1326` — номер строки уехал, место и способ те же.
- `window.contentView` остаётся `PltView`: `platform_cocoa.mm:1358-1362`
  (`view = [[PltView alloc] initWithFrame:frame]; … window.contentView = view`).
  Греп по всему дереву `contentView =|setContentView` вне тестов даёт **ровно одно**
  присваивание — это. Перепарентинга нет.
- Комментарий, объясняющий отказ от перепарентинга, жив и расширен:
  `platform_cocoa.mm:1364-1384`.
- Три чтения живы (номера строк из плана уехали, суть та же):
  1. `lib/shitty/ui_sidebar_tabs.mm:462` — `windowBackdropIsGlass()` смотрит
     `window.contentView.superview.subviews` (плюс `:957`, `:1331`, `:1499`, `:1593`);
  2. `lib/shitty/ui_window_tint.h:48` — `windowTintAlpha()` читает
     `window.contentView.layer.opaque` (строка та же, что в плане);
  3. `lib/shitty/render_metal.mm:1010` — `backgroundOpacity()` читает
     `metalLayer.opaque` с живого слоя (план ссылался на `:983`).
- Свойства подложки, оплаченные планом, сохранены: не принимает клики
  (`hitTest:` → `nil`, `platform_cocoa.mm:502-505` у стекла и `:486-489` у матовой),
  тянется авторезайзом (`:1446`), `translatesAutoresizingMaskIntoConstraints = YES`
  у стекла (`:1411`, ловушка Auto Layout из разведки), стиль `Regular` (`:1395`),
  `contentView` стекла намеренно пуст (`:1396-1404`).
- Октябрьское «двухслойное окно» **не сломало вариант A**: стеклянный лист панели
  ставится тем же способом — `ui_sidebar_tabs.mm:1421`
  `[frameView addSubview:glass positioned:NSWindowBelow relativeTo:content]`,
  `contentView` не двигается.

## Граница слоёв — платформенный двойник, мост, откат внутри платформы

**Выполнен; расхождение двух enum — намеренное решение командира, не дефект.**

- `plt::Backdrop {None, Blur, Glass}` — отдельный тип: `ext/plt/window.h:140-144`,
  с обоснованием в комментарии `:128-139` («only the backend knows whether the
  system … has glass at all, so Glass falling back to Blur happens here»).
  Дословно решение командира в борде, раздел «Волна 2: стекло в продукте»,
  «Решение про границу слоёв» (`docs/plans/state/liquid-glass-status.md:231`).
- Мост `platformBackdrop()` — `lib/shitty/application.cpp:1145-1155`, единственное
  место перехода; вызов `:1267` (`.backdrop = platformBackdrop(composer.opts->backgroundBlur)`).
- Откат `Glass`→`Blur` живёт **внутри** `platform_cocoa.mm:1388-1445`:
  `#if PLT_SDK_MACOS_26` + `@available(macOS 26.0, *)`, при невыполнении
  `backdrop == nil` → `PltBackdropView`. Молча — комментарий `:1417-1421`
  («a warning here would fire on every start…»), требование §4E соблюдено.
- `lib/shitty` в лице опций/моста/геометрии про `NSGlassEffectView` не знает:
  греп по `options.{h,cpp}`, `application.cpp`, `composer.{h,cpp}` — ноль.
  Прямые ссылки на `NSGlassEffectView` в `lib/shitty` живут **только** в хром-файлах
  `ui_sidebar_tabs.mm` и `ui_csd_tabs.mm` — это волна 3 (`T4`) и октябрьская панель,
  легитимно: борд «Волна 3» — «Хром получил собственные стеклянные вью… `ext/plt`
  не тронут: хром узнаёт про стекло из живой иерархии вью, а не из опции»
  (`liquid-glass-status.md:235-253`). Хром спрашивает живую иерархию
  (`windowBackdropIsGlass`, `ui_sidebar_tabs.mm:459-474`, `ui_csd_tabs.mm:255-262`),
  а не опцию — откат на старой системе не заставляет хром гасить свою краску.

## A1/A8 (и A7) — стекло не занимает места; резерв хрома не тронут

**Выполнен, доказано мутацией.**

Чтение:

- `Composer::contentInsets()` — сумма `chromeInsets() + paneInsets()`,
  `lib/shitty/composer.cpp:418-430`; `chromeInsets()` (`:363-368`) читает только
  резервы хрома и `panelLayer` (gap/pad/header). Греп `backgroundBlur|Backdrop`
  по `composer.{h,cpp}`, `grid_geometry.h`, `vterm.cpp` — **ноль совпадений**.
- Октябрьская панельная геометрия — отдельная фича со своими опциями:
  `setPanelLayer(layered(), opts->panelGap, sidebarPanelPad, sidebarPanelHeader)`
  (`ui_sidebar_tabs.mm:846`), условие `layeredWindowShown()`
  (`ui_window_tint.h:64-66`) читает `layeredWindow`, `sidebarTabs` и прозрачность —
  **не** `backgroundBlur`. Пересмотр легитимный: «двухслойное окно» нарисовано
  пользователем и зафиксировано коммитом `92dbc62d` («The window is two layers now,
  the way the user drew it»), опции `layeredWindow/panelGap/…` в обоих конфигах и
  README. Сетка двигается от `panelGap`, а не от стекла; при `off/blur/glass`
  с одинаковыми опциями геометрия одна и та же (пробник выше).
- Резерв хрома не тронут: `ui_sidebar_tabs.mm:842` —
  `setChromeReserve(ChromeSide::Left, shown() ? widthPoints() : 0)` (настоящая
  величина, план ссылался на `:676`); `ui_csd_tabs.mm:405` —
  `setChromeReserve(ChromeSide::Top, 0)` (литеральный ноль, пересмотр `A7`
  коммитом `6628ba59` в силе; план ссылался на `:309`).
- `vterm.cpp` свою геометрию знает сама (`A8`), чтений окна ноль —
  `pane_grid_guard` зелёный прямым запуском (ниже).

Мутация (временная, откатана):

- **Что сделано:** в `Composer::chromeInsets()` добавлено «стекло занимает место»:
  при `opts->backgroundBlur == BackdropMode::Glass` каждая сторона получает +8 px.
  Это ровно то нарушение, ради которого инвариант заведён.
- **Наблюдатель 1, поимённый, зелёный до мутации:**
  `ApplicationProduction::EveryPanesRectangleCrossesToTheSurfaceByTheChromeReserveAlone`
  (`lib/shitty/application_ut.cpp:1335`, премисса `reserveLeft == 3` в стиле `F7`).
  Под мутацией: **`OK: 1127, ERR: 1`, `EXIT=1`**, красный именно он
  (`reserveLeft == 3 failed, at application_ut.cpp:1335`). Тест гоняет настоящее
  приложение с продуктовым умолчанием `glass`, поэтому фикстура не вырождена.
- **Наблюдатель 2:** пробник «grid identical off vs glass» — под мутацией **FAIL**:
  `glass=(…, 780, 580, …)` против `off=(…, 796, 596, …)`; `off` vs `blur` остался
  зелёным (мутация ключевана на `Glass`).
- **Откат:** файл возвращён, `./build st_test unit_tests` `rc=0`,
  `unit_tests` снова **`OK: 1128`, `EXIT=0`**, пробник снова весь зелёный,
  `git status --porcelain` пуст.

Честная граница доказательства: юнит-фикстуры `Composer` стоят на инертном
инициализаторе `Off` и сами по себе мутацию не ловят (под мутацией весь_suite
`Composer` остался зелёным) — ловят её продуктовый тест `ApplicationProduction`
и пробник. Это названо, а не замолчано.

## Затвор C — `backgroundOpacity < 100` общий для blur/glass

**Выполнен.**

- Затвор один на оба режима: `platform_cocoa.mm:1363` —
  `if (options.backdrop != Backdrop::None && options.backgroundOpacity < 100)`.
- Предупреждение расширено на оба непустых режима: `options.cpp:1723-1724` —
  `backgroundBlur != BackdropMode::Off && backgroundOpacity == 100` →
  «has nothing to show while -backgroundOpacity is 100». Пробник: при 100
  `blur` и `glass` предупреждают, `off` молчит.
- Чтение с живого слоя, а не с опции: `render_metal.mm:990-1010` и
  `ui_window_tint.h:34-52` — обе дисциплины («спрашивать живой слой») сохранены.

## D — нейтральное имя класса, брендирование pt

**Выполнен.**

- Класс `PltGlassView` (`platform_cocoa.mm:165`), комментарий о нейтральности
  `:158-163`. Все ObjC-классы дерева — `Plt*`/`Terminal*` (греп `@interface`),
  брендированных имён нет.
- `tst/pretty_binary_branding.py`: **`pt rc=0`**, **`st rc=1`** (отрицательный
  контроль: «forbidden branding at byte offset 967313»). `strings` по `pt` даёт
  ровно одно вхождение `PltGlassView` — имя переживает `strip`, как и сказано в
  `CLAUDE.md`. Под 26.5 SDK: `pt rc=0` тоже.

## Контракт §5 — дамп печатает имя

**Выполнен.**

- `lib/shitty/test_mode.cpp:2602`: `background_blur=` + `backdropModeName(...)`;
  таблица имён `options.cpp:287-297` (`off`/`blur`/`glass`), одна на разбор и дамп
  (`options.h:61-64`).
- `tst/harness.py:341-358`: нечисловое значение кладётся строкой — поправка `T1`
  жива, числовые поля не задеты.
- Пробник: все три имени и оба псевдонима печатаются и читаются (таблица выше).
- Числовое значение enum не контракт: комментарий `options.h:53-54` на месте.

## E — откат по версии системы; SDK-гейты

**Выполнен; компиляция ветки отката доказана сборкой под 26.5 SDK.**

- Runtime-гейты: `@available(macOS 26.0, *)` — `platform_cocoa.mm:1390`, `:1907`;
  `@available(macOS 27.0, *)` — `:524` (override `cornerConfiguration`), `:1916`.
- Compile-time гейты в `.mm`, не в `build.py`:
  `PLT_SDK_MACOS_26/27` — `platform_cocoa.mm:41-51`;
  `UI_SDK_MACOS_26/27` — `ui_sidebar_tabs.mm:55-65`, `ui_csd_tabs.mm:41-50`.
  Греп `SDK_MACOS` по `build.py` — **ноль** (`rc=1`), как требует `CLAUDE.md`.
- Матовая ветка вне всех гейтов (`platform_cocoa.mm:1417-1445`) — компилируется
  всегда; `PltBackdropView` есть в обоих бинарниках (`strings`, по 1 вхождению).
- **Сборка под CI-шный SDK отдельным кешем** (рецепт `CLAUDE.md`, раздел macOS 27):
  `SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk ./build st pt -B .build26 --cache-dir .build26`
  → **`rc=0`**. `vtool -show-build .build26/st`: **`sdk 26.5`, `minos 26.5`**
  (против `sdk 27.2` у `.build/st`) — отдельный кеш действительно пересобрал,
  а не отдал штамп.
- Состояния гейтов различимы в бинарниках: `PltGlassView` в 26.5-бинарнике есть
  (`strings`, 1), 27-й селектор `invalidateCornerConfiguration`/`cornerConfiguration`
  в 26.5-бинарнике **отсутствует (0)**, в 27.2-бинарнике **присутствует (1)**.
  То есть под 26.5 ветка 27-х углов честно выключена, а ветка стекла 26 — жива.
- Выбор отката на системе < 26 на этой машине (27.2.1) не воспроизводится естественно.
  Он измерен `T3` на macOS 26.5.2 принудительным `@available(macOS 99.0, *)`:
  иерархия дала `PltBackdropView` (`docs/reports/T3-glass-backdrop-2026-09-05.md`,
  §6). Структура выбора в текущем коде та же (`backdrop == nil` → frosted).
  Повторный GUI-пробник не ставился: по борду (возобновление 2026-12-11) GUI-осмотр
  — очередь `R2-qa`, не одновременно с другими пробниками.
- CI-контекст: `ci.yml`/`release.yml` собирают на `macos-15` (SDK < 26 →
  `PLT_SDK_MACOS_26=0`, стекло выключено целиком, остаётся матовая ветка),
  `darwin-preview.yml` — на `macos-26`. Локальные сборки 27.2 и 26.5 покрывают
  оба состояния гейта 26/27.

## Пять гвардов — прямой запуск и проба каждый

Программы четырёх сканирующих гвардов подняты из `build.py` разбором AST
(как в `T3`), запущены `python3 -c`-эквивалентом напрямую, минуя `./build` и его
CAS-штампы. Пятый — своим скриптом. Корни сканирования подтверждены извлечением:
`('lib/shitty', 'lib/vterm', 'lib/embed', 'ext/plt', 'bin')` — `ext/plt` в них
есть, то есть зелень относится и к файлу волны 2.

Пробы первых четырёх поставлены в `lib/shitty/render_reference.cpp` — файл,
который читают все четыре (`pane_grid` берёт только `render*`,
`mouse_geometry` пропускает `*_ut.cpp` — приём из `CLAUDE.md`, назван прямо).
Каждая проба — временная, откатана до следующей.

| Гвард | Чистое дерево | С пробой | Проба | После отката |
|---|---|---|---|---|
| `border_pixels_guard` | `rc=0` | **`rc=1`**, назвал `render_reference.cpp:1164` | `composer.borderPixels()` | `rc=0` |
| `mouse_geometry_guard` | `rc=0` | **`rc=1`**, тот же файл:1164 | `mouseGeometry(composer)` (одноаргументная) | `rc=0` |
| `pane_grid_guard` | `rc=0` | **`rc=1`**, тот же файл:1164 | `composer.columns` | `rc=0` |
| `darwin_call_guard` | `rc=0` | **`rc=1`**, тот же файл:1164 | `createMetalRenderer()` вне `#if` | `rc=0` |
| `vterm_boundary` | `rc=0` | **`rc=1`**, назвал `vterm.cpp:20` | `#include <lib/shitty/composer.h>` в `lib/vterm/vterm.cpp` | `rc=0` |

После всех откатов `git status --porcelain` пуст, все пять снова `rc=0`.

## Легитимные пересмотры (не дефекты)

1. **Умолчание `backgroundBlur` — `glass`, не `off`.** Контракт §5 плана говорит
   «оба конфига несут `backgroundBlur = "off"`»; в дереве оба несут `"glass"`
   (`bin/st/shitty.toml:24`, `bin/pt/pretty.toml:24`), `hardDefault "glass"`
   (`options.cpp:86`), README описывает умолчание `glass` над `opacity 60`.
   Основание: `T8` (2026-09-06, «пятнадцать умолчаний», решение пользователя,
   борд `liquid-glass-status.md:356-392`) и `F-vk-alpha` (борд :451-476).
   Код прав; устарела строка плана — находка З-1 ниже.
2. **Слияние контейнером отвергнуто измерением (`T4`).** `NSGlassEffectContainerView`
   гасит стекло хрома/пилюлю; хром получил собственные вью, шов принят.
   Борд «Волна 3» (:235-253) и `T5` (:294). В коде: контейнера нет, листы хрома
   самостоятельные (`ui_csd_tabs.mm:649-690`, `ui_sidebar_tabs.mm:1142-1180`).
3. **Пилюля 6 pt и тон сайдбара к `fg` (`T10`), плоская селекция на двухслойной
   поверхности (октябрь).** `sidebarPillRadius = 6` (`ui_sidebar_tabs.mm:560`),
   `sidebarGlassTone = 0.04` к `fg` (`:596`, `:2174`), на layered-поверхности
   пилюля не рисуется вовсе (`:1150`, коммит `33fb136f`). Борд `T9`/`T10`
   (:545-558) — решения пользователя, пересмотр `T5`/`T6` самим пользователем.
4. **Двухслойное окно (октябрь).** Геометрия панели через `setPanelLayer()` —
   отдельная опционная фича, не «стекло заняло место»; см. раздел A1/A8.

## Находки

### З-1 (замечание). Строка контракта §5 плана устарела: «оба конфига несут `backgroundBlur = "off"`»

- **Где:** `docs/plans/2026-09-05-liquid-glass.md:107` против
  `bin/st/shitty.toml:24`, `bin/pt/pretty.toml:24`, `options.cpp:86`.
- **Что:** умолчание пересмотрено `T8` легитимно (борд :356-392), но в плане
  пересмотр не помечен. Цена бездействия: следующий агент, читающий §5 как
  источник правды, «починит» конфиги обратно на `off` и молча отменит
  пользовательское умолчание — ровно тот класс, который скилл требует помечать
  в документе, а не переписывать молча.
- **Что делать:** пометить строку §5 пересмотренной (дата, основание — `T8`,
  ссылка на борд). Правка плана — задача командира/`F2`, не этого ревью.
- **Заметность:** не видно (код прав, документ молчит).

### Сущ-1 (существовавшая, в отложенном борда). Linux: `blur`/`glass` не рисует ничего и молчит

- **Где:** `lib/shitty/render_vk.cpp` — обращений к `backgroundBlur` нет вовсе;
  единственное предупрежение — про opacity на поверхности без
  `PRE_MULTIPLIED` (`:1314-1322`). Затвор `options.cpp:1723` требует
  `opacity == 100`, поэтому при продуктовом умолчании `glass` + `60` на Linux
  предупреждения нет.
- **Основание:** борд, «Отложено, переживает план», пункт 1
  (`liquid-glass-status.md:499`); заведено `F-vk-alpha` 2026-09-06 — до этого
  ревью. Решение пользователя (предупреждать или реализовать), не дефект волны 2.
- **На вердикт не влияет.**

### Сущ-2 (существовавшая, в отложенном борда). Неактивное окно на macOS не измерено

- **Где:** `platform_cocoa.mm:1434-1442` — у `NSGlassEffectView` нет аналога
  `NSVisualEffectStateActive`; что стекло делает при уходе фокуса, не измерено
  ни разведкой, ни `T3`, ни этим ревью (машина 27.2.1, GUI-пробники — очередь
  `R2-qa` по борду).
- **Основание:** борд :233 («Оговорка, которую нельзя закрыть кодом») и
  «Отложено», пункт 2 (:500). Пункт ручного осмотра `R2-qa`.
- **На вердикт не влияет.**

Прочее из отложенного борда (пункты 3–10: `pointerPresence`, `InputBindings`,
`QuickGeometry`, симметричное удаление ключей, `sidebar_tab_tint` без наблюдателя,
`arch-mac`, Vulkan-многопанельность) — вне предмета `R2-arch`, не перепроверялось
и не считается. Сторож чётности и дамп в текущем дереве зелёные (34/34), поэтому
пункты 6–7 отложенного на волну 2 не проецируются.

## Что осталось другим очередям

- `R2-qa`: визуальный осмотр стекла под текстом, **неактивное окно** (Сущ-2),
  поведение при уходе фокуса; GUI-пробники не одновременно с `R3-qa` (борд).
- `R2-test`: чувствительность новых тестов (`platform_cocoa_ut.mm`,
  `application_ut.cpp`, `tst/test_glass_backdrop.py`) — в текущем дереве
  `platform_cocoa_ut.mm` тестов подложки не содержит (греп `Backdrop|Glass` пуст),
  это работа `R2-test`, не дефект волны 2.
- `F2`: пометка пересмотра в §5 плана (З-1), если командир сочтёт нужной.

## Приложение: команды и коды возврата (сводка)

```
./build st pt --clear && ./build unit_tests pty_test_helper plt_unit_tests st_test pt_test toml_dump example   rc=0
SHITTY_PTY_TEST_HELPER=$PWD/.build/pty_test_helper .build/unit_tests < /dev/null   OK: 1128, rc=0
.build/ext/plt/plt_unit_tests < /dev/null                                          OK: 54, rc=0
./build -k test_suite test_suite_prod_parser                                       rc=1, 13 красных, diff с эталоном пуст
python3 tst/pretty_binary_branding.py .build/pt                                    rc=0
python3 tst/pretty_binary_branding.py .build/st                                    rc=1 (контроль)
.build/toml_dump bin/st/shitty.toml ; .build/toml_dump bin/pt/pretty.toml          rc=0 ; rc=0
python3 tst/test_config.py (env build.py:1393-1401, FONTCONFIG=0)                  Ran 34, OK
python3 /tmp/r2arch/probe_modes.py $PWD                                            FAILURES: none
# гварды напрямую (программы извлечены AST из build.py):
python3 /tmp/r2arch/guard_{border_pixels,mouse_geometry,pane_grid,darwin_call}.py  rc=0 каждый
python3 lib/vterm/check_includes.py lib/vterm /tmp/r2arch/vb.stamp                 rc=0
# пробы: каждый гвард rc=1 со своей пробой (таблица выше), после отката rc=0
# мутация chromeInsets()+8 при Glass:
./build st_test unit_tests                                                         rc=0
unit_tests                                                                         OK: 1127, ERR: 1, rc=1
probe_modes.py                                                                     FAIL grid identical off vs glass
# откат, пересборка: unit_tests OK: 1128 rc=0, пробник зелёный, git status пуст
SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk ./build st pt -B .build26 --cache-dir .build26   rc=0
vtool -show-build .build26/st                                                      sdk 26.5, minos 26.5
strings .build26/st | grep -c PltGlassView                                         1
strings .build26/st | grep -c 'cornerConfiguration'                                0   (в .build/st — 1)
python3 tst/pretty_binary_branding.py .build26/pt                                  rc=0
```
