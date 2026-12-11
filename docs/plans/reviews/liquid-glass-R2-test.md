Находок: 0 блок / 0 важн / 1 зам / 0 сущ

# Тесты: волна 2 (T3) liquid-glass — PASS_WITH_FINDINGS

- **SHA:** `0653e7d5` — вершина ветки `test/R2-liquid-glass` (от `c80b66f6`); коммиты тестов: `79ac01bb`, `0653e7d5`
- **Дата:** 2026-12-11
- **Статус:** PASS_WITH_FINDINGS
- **Скоуп:** задача `R2-test` плана `docs/plans/2026-09-05-liquid-glass.md`; по борду («Возобновление 2026-12-11») проверяется ТЕКУЩЕЕ состояние `master` (`c80b66f6`), не исторический дифф T3. Файлы волны: `ext/plt/platform_cocoa.mm`, `ext/plt/window.h`, `lib/shitty/application.cpp`; контракт дампа §5 — `lib/shitty/options.cpp`, `lib/shitty/test_mode.cpp`.
- **Режим:** дозавершение после лимита ходов первого агента. Тесты не переписывались; этот круг — финальные прогоны с кодами возврата, положительные контроля пяти гвардов, перепроверка мутаций поимённо (выводы первого агента не сохранились в логах), отчёт.
- **Машина:** macOS 27.2, arm64, SDK 27 по умолчанию. Worktree `.qwen/worktrees/agent-general-purpose-1224523d`, дерево чистое, продакшн-код не правился (временные мутации и пробы откатаны, CAS бинарников побайтово совпадает с чистовой сборкой).
- **Эталон:** `/tmp/lg-baseline-2026-12-11/` командира на `c80b66f6`: `unit_tests OK: 1128`, `plt_unit_tests OK: 54`, набор режимом `./build -k test_suite test_suite_prod_parser` — 13 красных поимённо (`reds.txt`).

## Итог

15 новых тестов (9 plt + 3 unit + 3 питоновских) зелёные и чувствительные: 15 из 17 точечных мутаций пойманы поимённо, каждый новый тест хотя бы раз назван покрасневшим. Наборы поимённо равны эталону (13 красных, все унаследованные). Пять гвардов зелёные прямым запуском, каждый покраснел на пробе в файле, который он читает. Одна находка уровня «замечание»: выход override `cornerConfiguration` (macOS 27) не наблюдается ни одним тестом — два мутанта выжили; публичного API чтения формы нет, закрывать headless нечем, пункт передаётся R2-qa. Волну можно двигать дальше.

## Что покрыто

Тесты добавлены первым агентом в коммитах `79ac01bb` и `0653e7d5`; этот круг их не менял.

| Наблюдатель | Файл | Кейсы |
|---|---|---|
| `PlatformCocoaBackdrop` (8) + `GlassTakesTheQuickCornerRadiusAtConstruction` (1), `plt_unit_tests` | `ext/plt/platform_cocoa_ut.mm` | off не создаёт подложки; blur — матовое стекло с material/blending/state/маской/порядком; glass — системное стекло там, где доступно (класс, style Regular, contentView nil, translatesAutoresizing YES), откат на frosted иначе; затвор opacity 100 в обоих режимах; hitTest невидим; авторезайз honoured; синхронизация углов (live-тоггл и конструирование quick-окна); contentView остаётся PltView во всех режимах |
| `ApplicationBackdropBridge` (3), `unit_tests` | `lib/shitty/application_ut.cpp` | мост Off/Blur/Glass → None/Blur/Glass через spy-платформу на реальном прогоне; премисса `fired && windows == 1 && opacity == 70` не даёт тестам пройти на never-called мосте |
| `BackdropDumpContractTest` (3), питоновский набор | `tst/test_glass_backdrop.py` | контракт §5 через реальный бинарник: все три имени с командной строки, имя-не-число, псевдонимы TOML `true`→blur и `false`→off |

Добавлено тестов: **15** (plt 9, unit 3, питоновских 3). Окна не ordered front, приложение остаётся Accessory — ни одного снимка экрана, приватность по правилу командира соблюдена.

## Результат прогонов (коды возврата)

Базовый прогон первого агента до тестов (`/tmp/r2-base-*.log`): `OK: 1128` / `OK: 54` — совпадает с эталоном.

| Прогон | Команда | rc | Итог | Лог |
|---|---|---|---|---|
| Сборка | `./build st pt unit_tests pty_test_helper plt_unit_tests st_test pt_test toml_dump example` | 0 | полностью из кеша: бинарники CAS-идентичны чистой сборке HEAD | `/tmp/r2-verify-build.log` |
| unit | `SHITTY_PTY_TEST_HELPER=$PWD/.build/pty_test_helper .build/unit_tests < /dev/null` | 0 | `OK: 1131` = 1128 + 3 моста | `/tmp/r2-verify-unit.log` |
| plt | `.build/ext/plt/plt_unit_tests < /dev/null` | 0 | `OK: 63` = 54 + 9 подложки | `/tmp/r2-verify-plt.log` |
| Набор | `./build -k test_suite test_suite_prod_parser` | 1 | 13 красных **поимённо равны** эталону (`diff` пуст); `18 node(s) failed` — как в эталоне | `/tmp/r2-verify-suite.log`, `/tmp/r2-verify-reds.txt` |
| Бренд | `python3 tst/pretty_binary_branding.py .build/pt` | 0 | чисто | `/tmp/r2-verify-brand-pt.log` |
| Бренд-контроль | `python3 tst/pretty_binary_branding.py .build/st` | 1 | находит `shitty` в st — проверяющий жив | `/tmp/r2-verify-brand-st.log` |
| Повтор после мутаций | unit и plt теми же командами | 0 / 0 | `OK: 1131` / `OK: 63` | `/tmp/r2-final2-unit.log`, `/tmp/r2-final2-plt.log` |

Полный прогон набора первым агентом (`/tmp/r2-suite.log`, 11:00, все группы): 13 красных поимённо равны эталону, все три питоновских теста дампа зелёные, мосты зелёные, сумма `OK:` по 20 unit-группам = 1131. В перепроверочном прогоне unit-группы взяты из кеша штампов — ключ штампа включает содержимое бинарника, значит бинарник того прогона CAS-идентичен нынешнему чистому; состояние мутации в нём исключено.

`EXIT=148` в этом круге не встретился (перезапуск по правилу CLAUDE.md был готов, не понадобился). Итоговые строки `OK: N` на месте во всех прогонах — обрывов набора не было.

Стабильность: новые тесты зелёные в ≥4 прогонах (10:52, 11:02, перепроверка, повтор после мутаций); миганий нет.

## Критерии T3 — чем подтверждён каждый

| Критерий | Подтверждение |
|---|---|
| `-backgroundBlur glass -backgroundOpacity 70` — стекло **под текстом** | headless: `GlassCreatesTheSystemGlassBelowTheContentWhereAvailable` (класс PltGlassView, style Regular, вставка `NSWindowBelow` под contentView, hitTest nil, contentView стекла nil, translatesAutoresizing YES) + мутации P1/P8/P9. Пиксельная половина (размытый рабочий стол, чёткий текст) — R2-qa, снимков нет по правилу приватности |
| `-backgroundBlur blur` неотличим от сегодняшнего | `BlurCreatesTheFrostedBackdropBelowTheContent`: material UnderWindowBackground, blending BehindWindow, state Active, маска, порядок ниже contentView; мутации P5/P6. Пиксельное «неотличим» — R2-qa |
| `-backgroundBlur off` не создаёт подложки | `OffCreatesNoBackdropAndKeepsTheContentView`; мутация P3 (снять затвор None) краснит его поимённо |
| При `backgroundOpacity 100` стекла не видно и предупреждение выдано | `OpaqueBackgroundSuppressesTheBackdropInBothModes` (оба режима), мутация P2. Предупреждение: существующий наблюдатель `tst/test_config.py:559-571` (`has nothing to show` в stderr для всех трёх режимов) — зелёный в наборе, вне 13 красных |
| `window.contentView` остаётся `PltView` | `ContentViewStaysPltViewInEveryMode` (все три режима + подложка — sibling, не contentView и не его родитель); мутация P9 (вариант C: `window.contentView = backdrop`) краснит его поимённо |
| Ветка отката компилируется и выбирается | Компиляция: R2-arch собрал под `MacOSX26.5.sdk` отдельным кешем — зелёно. Выбираемость: P1 принудительно уводит glass в frosted — продукт создаёт frosted, тест на этой ОС краснеет (ветка достижима и наблюдается); `#else`-половина теста утверждает frosted на старых системах. Реальный прогон на macOS<26 — R2-qa |
| `tst/pretty_binary_branding.py` зелёный | rc=0 на `.build/pt`; положительный контроль на st rc=1 |
| Пять гвардов зелёные **прямым запуском** | раздел ниже |
| §2.8 плана: unit без потерянных имён, набор без новых красных | `OK: 1131` = 1128 + 3; `OK: 63` = 54 + 9; 13 красных поимённо = эталон |

## Пять гвардов — прямой запуск и проба каждый

Программы четырёх сканирующих гвардов извлечены из `build.py` AST-разбором (`/tmp/r2-guard-extract.py`: собирает присваивания `guard_scan_roots`, `guard_scan_suffixes`, `guard_source_reader`, allowance-словарей и `*_guard_program`, исполняет только их) и запущены `python3 -c`-эквивалентом мимо `./build` и CAS-штампов. `vterm_boundary` — прямым запуском `python3 lib/vterm/check_includes.py lib/vterm /tmp/r2-vb-probe.stamp`. Лог: `/tmp/r2-guard-controls.log`.

| Гвард | Чистое дерево | Проба (файл, который гвард читает) | rc пробы | Откат |
|---|---|---|---|---|
| `border_pixels` | 0 | `composer.borderPixels()` в `lib/shitty/render_reference.cpp` | 1, назвал `render_reference.cpp:1161` | 0 |
| `mouse_geometry` | 0 | `mouseGeometry(composer)` (одноаргументная) в `render_reference.cpp` — не `_ut.cpp`, которые гвард пропускает | 1, назвал `render_reference.cpp:1161` | 0 |
| `pane_grid` | 0 | `composer.geometry.columns` в `render_reference.cpp` — имя начинается на `render`, единственные файлы, которые гвард читает | 1, назвал `render_reference.cpp:1161` | 0 |
| `darwin_call` | 0 | вызов `createMetalRenderer()` (из живого tracked-множества) в `render_reference.cpp` вне `#if` | 1, назвал строку и символ | 0 |
| `vterm_boundary` | 0 | `#include "lib/shitty/composer.h"` в `lib/vterm/vterm.cpp` | 1, назвал `vterm.cpp:10354` | 0 |

Пробы ставились в продакшн-файлы временно и откатаны копией originals; `git status` после всех проб пуст. Положительный контроль первого агента на `border_pixels` (`/tmp/r2-guard-probe.out`) воспроизведён и расширен на остальные четыре.

## Чувствительность тестов — таблица мутаций

Все наблюдатели **зелёные до мутации** (`OK: 1131`, `OK: 63`, три питоновских теста зелёные в наборе). Мутации вносились по одной, с пересборкой только затронутой цели, полным прогоном наблюдателя и откатом файла; выводы первого агента не сохранились, поэтому все мутации перепроверены этим кругом заново. Логи: `/tmp/r2-mutations/<id>.{build,run}.log`, сводки `summary.txt`, `summary2.txt`.

| # | Мутация (файл:строка) | Покрасневшие тесты поимённо | rc | Откат |
|---|---|---|---|---|
| P1 | выбор класса glass отключён: `if (false && …)` (`platform_cocoa.mm:1389`) | `GlassCreatesTheSystemGlassBelowTheContentWhereAvailable`, `GlassCornersFollowTheWindowRadius`, `GlassTakesTheQuickCornerRadiusAtConstruction` | 3 | чист |
| P2 | затвор opacity `< 100` → `<= 100` (`:1363`) | `OpaqueBackgroundSuppressesTheBackdropInBothModes` | 1 | чист |
| P3 | затвор `backdrop != None` снят (`:1363`) | `OffCreatesNoBackdropAndKeepsTheContentView` | 1 | чист |
| P4 | вызов конструктора `requestCornerRadius(quickCornerRadius)` → no-op (`:1485`) | `GlassTakesTheQuickCornerRadiusAtConstruction` (cornerRadius 0 ≠ 14) | 1 | чист |
| P5 | autoresizingMask → `NSViewNotSizable` (`:1446`) | `BackdropResizesWithTheWindow`, `BlurCreatesTheFrostedBackdropBelowTheContent`, `GlassCreatesTheSystemGlassBelowTheContentWhereAvailable` | 3 | чист |
| P6 | hitTest frosted `nil` → `self` (`:487-490`) | `BackdropIsInvisibleToHitTesting`, `BlurCreatesTheFrostedBackdropBelowTheContent` | 2 | чист |
| P7 | запись `cornerRadius` в live-синхронизации убрана (`:1908`) | `GlassCornersFollowTheWindowRadius`, `GlassTakesTheQuickCornerRadiusAtConstruction` | 2 | чист |
| P8 | подложка перепарентена в contentView (`:1450`) | 6 тестов: `BackdropIsInvisibleToHitTesting`, `BackdropResizesWithTheWindow`, `BlurCreates…`, `GlassCorners…`, `GlassCreates…`, `GlassTakesTheQuick…` | 6 | чист |
| P9 | вариант C: `window.contentView = backdrop` (`:1450`) | 7 тестов, включая `ContentViewStaysPltViewInEveryMode` | 7 | чист |
| U1 | мост Glass → Blur (`application.cpp:1152`) | `ApplicationBackdropBridge::GlassCrossesAsGlass` | 1 | чист |
| U2 | мост Blur → None (`:1150`) | `ApplicationBackdropBridge::BlurCrossesAsBlur` | 1 | чист |
| U3 | мост Off → Blur (`:1148`) | `ApplicationBackdropBridge::OffCrossesAsNone` | 1 | чист |
| O1 | псевдоним `false` удалён (`options.cpp:1402`) | ERROR `test_toml_false_alias_dumps_off` (бинарник отказывается стартовать) | 1 | чист |
| O2 | псевдоним `true` удалён (`:1406`) | ERROR `test_toml_true_alias_dumps_blur` | 1 | чист |
| O3 | дамп печатает число вместо имени (`test_mode.cpp:2602`) | FAIL все три: `test_each_command_line_mode_dumps_its_own_name`, `test_toml_true_alias_dumps_blur`, `test_toml_false_alias_dumps_off` | 1 | чист |
| P10 | override `cornerConfiguration` игнорирует floor: `…WithMinimum:0.0` (`:526`) | **выжил: OK: 63** — находка З-1 | 0 | чист |
| P11 | `[glass invalidateCornerConfiguration]` удалён (`:1919`) | **выжил: OK: 63** — находка З-1 | 0 | чист |

**15 из 17 мутаций пойманы; каждый из 15 новых тестов хотя бы раз назван покрасневшим.** Два выживших — один класс (выход 27-й конфигурации углов не наблюдается), оформлены находкой З-1, а не расширением работы.

Восстановление доказано механически: после всех мутаций `./build plt_unit_tests unit_tests st_test` rc=0, и CAS-ссылки всех трёх бинарников побайтово равны ссылкам до мутаций (`/tmp/r2-mutations/cas-before.txt` = `cas-after.txt` = финальная проверка). `git status` пуст, `MERGE_HEAD` отсутствует.

Не переспецифицированы: правок-гипотез нет (находка — дыра покрытия, не дефект кода); тесты утверждают наблюдаемое поведение через публичный интерфейс и runtime-чтение ivar там, где класс объявлен в `.mm` (единственный способ без второй `@interface`), премиссы F7 на месте в мостах и питоновском контракте.

Mutation-тестирование инструментом (Stryker/mutmut и т.п.) в проекте не настроено — не ставился; точечные мутации выше.

## Находки

### З-1 (замечание, тестируемость). Выход override `cornerConfiguration` на macOS 27 не наблюдается ни одним тестом

- **Где:** `ext/plt/platform_cocoa.mm:524-527` (override возвращает concentric-конфигурацию с floor из ivar) и `:1919` (инвалидация кеша конфигурации).
- **Доказательство:** мутанты P10 (floor заменён на `0.0`) и P11 (инвалидация удалена) — оба `OK: 63`, ни одного красного. Тесты `GlassCornersFollowTheWindowRadius` и `GlassTakesTheQuickCornerRadiusAtConstruction` читают **входы** (ivar `concentricFloor` через runtime, свойство `cornerRadius`), но не **выход** override. Ассерт `[glass cornerConfiguration] != nil` вакуумный: по измерению T9 (CLAUDE.md) AppKit на 27 синтезирует конфигурацию у любого `NSGlassEffectView`, проверка всегда истинна.
- **Чем грозит:** на macOS 27 форму стекла определяет именно конфигурация (T9: «where both are set, the configuration is what the glass takes»). Регрессия в override — например, потеря floor или инвалидации — молча меняет видимые углы стекла на машине этой ОС, и набор остаётся зелёным. Код сегодня корректен (чтение + измерения T9 + R2-arch); находка о защите, не о дефекте.
- **Экземпляры:** искал по дереву `concentricFloor`, `invalidateCornerConfiguration`, `cornerConfiguration`: у PltGlassView floor читает только override, инвалидация одна — два мутанта покрывают класс целиком. Ещё один override есть в `lib/shitty/ui_csd_tabs.mm:83` — территория R3-test, здесь не проверялся.
- **Предлагается:** headless-наблюдатель через публичный API невозможен — в SDK 27 у `NSViewCornerConfiguration`/`NSViewCornerRadius` нет читаемых instance-свойств (проверено по заголовкам). Варианты: runtime-интроспекция возвращённого объекта (хрупко, частный класс) либо пункт визуальной проверки концентричности углов в R2-qa. Решение о цене — за командиром; в этой волне тесты не расширялись.

Блокирующих и важных находок нет. Существовавших — нет новых: Сущ-1 (Linux blur/glass молчит) и Сущ-2 (неактивное окно) уже подняты R2-arch и записаны в борде, не повторяются.

## Что осталось непокрытым headless — передаётся R2-qa

1. **Поведение стекла у неактивного окна** — обязательный пункт плана: разведка его не измерила, у `NSGlassEffectView` нет API `state` (frosted держится Active и это проверено тестом, стекло — нет). Смотреть глазами: не мигает ли стекло при уходе фокуса.
2. **Реальный откат на macOS<26** — компиляция ветки доказана R2-arch (SDK 26.5), выбираемость — мутацией P1; фактический прогон на старой ОС не выполнялся.
3. **Пиксельные критерии** — стекло под текстом (размытый рабочий стол, чёткий текст), blur неотличим от сегодняшнего, концентричность углов на 27 (связано с З-1). Снимков нет по решению командира о приватности; визуальный проход — R2-qa.
4. **Цена кадра в числах GPU** — вне скоупа плана (нужен `powermetrics` с sudo), верхняя граница риска принята.

## Покрытие

- Изменённые строки: **null** — инструмент сбора покрытия для C++/ObjC в проекте не настроен, ради одного прогона не ставился (решение команды). Дифф ветки к `c80b66f6` — **только тестовые файлы** (548 строк тестов, 0 строк продакшна), поэтому «покрытие изменённых строк» в продуктовом смысле неприменимо.
- Вместо процента — таблица критериев T3 выше: каждый критерий имеет поимённого наблюдателя либо явно передан R2-qa с причиной. Непокрытое headless перечислено в разделе передачи и в З-1.

## Допущения

- Вызов делегированный, спрашивать некого. Готовые тесты первого агента приняты как есть; этот круг добавил только прогоны, контроля и отчёт.
- Финальные логи первого агента (`/tmp/r2-final-*.log`) содержали итоговые строки, но не коды возврата, а лог финальной сборки был пуст — поэтому unit/plt/набор перепрогнаны заново с фиксацией rc; результаты совпали. Пустой лог сборки объяснён: полностью кеш-попадание, CAS-идентичность проверена.
- Выводы мутаций первого агента не сохранились в файлах — все 15 мутаций перепроверены заново с поимёнными покраснениями; два дополнительных мутанта (P10/P11) поставлены для проверки подозреваемой дыры и выжили — оформлены находкой, тесты не расширявались.
- Пробы гвардов ставились в `render_reference.cpp` (читается всеми четырьмя текстовыми гвардами, не `_ut.cpp`, имя на `render`) и `vterm.cpp` — по правилу CLAUDE.md «гварды читают не все файлы»; временные правки откатаны, дерево чистое.
- Окружение одиночного питоновского прогона зеркалирует групповое из `build.py:1393` с `SHITTY_TEST_FONTCONFIG=0` (CLAUDE.md, `optional_pkg()` на darwin).
- Находки R1-test и R2-arch (включая Сущ-1/2 и вакуумность `!= nil`, уже описанную в CLAUDE.md) не повторяются как новые; З-1 опирается на них, но добавляет измеренных выживших мутантов.

## Было сломано до начала работы

13 красных питоновского набора — унаследованные, поимённо равны эталону командира на чистом `c80b66f6` (`/tmp/lg-baseline-2026-12-11/reds.txt`): штрихи BDF (`test_bitmap_font_render`, 7), цветной ZWJ (`test_color_font_render`, 1), синтезированные символы (`test_synthesized_symbols`, 2), resolver пути шрифта (`test_font_resolver`, 1), metrics strikes (`test_bitmap_font_render`, ещё 2). Вне скоупа волны, не тронуты.
