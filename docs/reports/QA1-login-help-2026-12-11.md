# QA-1. Встроенный `-help` честно описывает умолчание `login`

- **Дата:** 2026-12-11
- **Ветка:** `fix/QA1-login-help` (база `master` = `c80b66f6`, как закреплено в брифе)
- **Коммиты:** `311dd612` (тест-наблюдатель), `be9c6656` (текст справки)
- **Статус:** DONE локально на macOS; Linux/libstdc++ — компенсирующий gate CI (см. ограничения)

## Что сделано и зачем

Находка QA-1 (`docs/plans/reviews/upstream-stability-sync-R1-qa.md`, раздел 5): встроенная
справка печатала `-login Start shell as a login shell (default: false)`, хотя с T3 desktop-launch
на macOS (parent == 1) при источнике `HardDefault` эффективно даёт `login=true`. Встроенная
документация противоречила поведению именно на пути, ради которого сделан T3.

`helpDescr` опции `login` (`lib/shitty/options.cpp:110`) теперь называет все три факта:
`false` — hard default обычного запуска; macOS desktop launch (Finder/Dock) умолчательно
`true`; явные `-login`/`+login` и конфиг всегда побеждают. Напечатанная строка (оба бренда
побайтово одинакова):

```
  -login                   Start shell as a login shell; false is the hard default of an ordinary shell launch, a macOS desktop launch (Finder/Dock) defaults to true, and explicit -login/+login or config always wins (default: false)
```

Колонка `hardDefault` и generic suffix `(default: …)` в `printUsage()` **не менялись** (Р4:
hard default опции не меняется; инициализаторы `options.h` инертны и не тронуты). Поведение
разбора не менялось вовсе — правка только текста.

## Изменённые файлы

- `lib/shitty/options.cpp` — одна строка: `helpDescr` опции `login` в `optionsTable`.
- `tst/test_options.py` — новый тест `test_login_help_names_the_desktop_default_and_the_explicit_override`
  (наблюдатель текста справки; существующие тесты не удалялись и не skip-ались).
- `docs/reports/QA1-login-help-2026-12-11.md` — этот отчёт.

`bin/st/shitty.toml` и `bin/pt/pretty.toml` **не правились**: строки `# CLI: -login / +login`
в обоих файлах уже описывают desktop-поведение (правка R1-qa) и побайтово совпадают;
паритетный сторож `ExampleConfigParityTest` читает только имена опций («rewording a
description is not a divergence», `tst/test_config.py`). Подтверждено прогоном
`test_config.py` — 34/34 OK, включая parity и `test_example_config_documents_every_public_cli_option`.

## Ключевые решения

- **Наблюдатель — в Python, не в C++.** Конвенция репозитория, зафиксированная R1-test
  комментарием над `EveryBackdropSpellingParsesAndTheNamesPrintBackUnchanged`
  (`lib/shitty/options_ut.cpp`): хвост `(default: …)` требует живого `-help` и живёт в
  `tst/test_options.py`. Тест переиспользует готовый приём разбора строк справки из
  `test_background_blur_is_listed_in_help_with_its_values_and_default` (regex-словарь),
  новых хелперов не заведено. Семантика login (desktop/HardDefault/явный override/reload)
  уже закрыта четырьмя C++ тестами T3 в `options_ut.cpp` — дублировать не стал.
- **Формулировка** — одна строка с `;`-разделителями в стиле остальных `helpDescr`
  (образец длины — `promptEditor`), ASCII, бренд-нейтральная (подстроки `shitty` нет ни
  в одном регистре); согласована с README и `# CLI:`-комментариями, исправленными R1-qa.
- **Премисса внутри теста** (приём F7 против вырожденной фикстуры): до проверки текста
  тест утверждает, что хвост `(default: false)` у `login` печатается (hard default не
  changed), а у `-config` хвоста нет вовсе — свидетель с другой стороны механизма.
- **База ветки.** Worktree был создан от `7507ba0d` (докладная ветка), а бриф явно закрепил
  базу `master` = `c80b66f6`; ветка создана от `c80b66f6`. Решение записано, не спрашивал.
- **Эталон красных.** `/tmp/lg-baseline-2026-12-11/reds.txt` снимался параллельным раннером
  командира в главном дереве на том же базовом коммите (`HEAD`-файл эталона = `c80b66f6`)
  тем же режимом (`run.sh` эталона совпадает с командами брифа). Файл появился до моего
  итогового прогона; свой дублирующий эталон не снимал — числа и режим совпадают, сверка
  поимённая. Главное дерево не тронуто (все сборки и прогоны — в этом worktree).
- **Ponytail-плагин в сессии недоступен** (команд `/ponytail` нет); лестница применена
  вручную: переиспользованы существующий механизм `helpDescr`/suffix и существующий
  тестовый приём; новых зависимостей нет. Установка при желании:
  `/plugin marketplace add DietrichGebert/ponytail`, затем `/plugin install ponytail@ponytail`.

## Как проверено (точные команды и коды возврата)

Все команды — из корня worktree
`/Users/kibomibo/Projects/github.com/shitty/.qwen/worktrees/agent-general-purpose-961566bc`.

### Тест-наблюдатель: красный до правки, зелёный после, чувствительность к мутации

Окружение штатного режима (скопировано с `env=` питоновских групп `build.py:1393`):
`TMPDIR=$PWD/.build/tmp/qa1-manual`, `SHITTY_TEST_BINARY=$PWD/.build/st_test`,
`SHITTY_PRETTY_TEST_BINARY=$PWD/.build/pt_test`, `SHITTY_TOML_DUMP_BINARY=$PWD/.build/toml_dump`,
`SHITTY_EMBED_EXAMPLE_BINARY=$PWD/.build/example`, `SHITTY_TEST_FONTCONFIG=0` (darwin,
`optional_pkg`), `SHITTY_TEST_PLATFORM=cocoa`, `SHITTY_TEST_VERSION=$(date +%Y.%m.%d)`
(сборка и прогон в один день).

1. **Красный на исходном тексте** (тест добавлен до правки, `./build st_test pt_test toml_dump example` rc=0):
   `python3 -m unittest discover -s tst -p "test_options.py" -k login_help -v` →
   `FAIL … AssertionError: 'hard default' not found in 'Start shell as a login shell (default: false)'`
   — падение ровно по причине QA-1, не из-за опечатки в тесте.
2. **Зелёный после правки:** та же команда → `Ran 1 test … OK`, rc=0.
3. **Мутация:** из `helpDescr` удалена только desktop-клауза
   `a macOS desktop launch (Finder/Dock) defaults to true, and ` (остальной текст цел),
   `./build st_test` rc=0, та же команда → **rc=1**,
   `FAIL: test_login_help_names_the_desktop_default_and_the_explicit_override …
   AssertionError: 'macOS desktop launch' not found in '…false is the hard default of an
   ordinary shell launch, explicit -login/+login or config always wins (default: false)'`.
   Названный поимённо тест покраснел; до мутации был зелёный (п. 2).
4. **Мутация откачена** (`git checkout -- lib/shitty/options.cpp` к коммиту `be9c6656`),
   `./build st_test` rc=0, та же команда → `OK`, rc=0. Рабочее дерево чисто.

### Полная проверка

| Команда | Результат |
   |---|---|
| `./build st pt --clear` | rc=0 |
| `./build unit_tests pty_test_helper plt_unit_tests st_test pt_test toml_dump example` | rc=0 (пересборка после `--clear`, снявшего симлинки остальных целей) |
| `SHITTY_PTY_TEST_HELPER=$PWD/.build/pty_test_helper .build/unit_tests < /dev/null` | попытка 1: **rc=0**, итоговая строка **`OK: 1128`** (совпадает с эталоном `OK: 1128`; `EXIT=148` не встретился, перезапуск не понадобился; `EXIT=139` не было) |
| `.build/ext/plt/plt_unit_tests < /dev/null` | rc=0, **`OK: 54`** (как эталон) |
| `python3 -m unittest discover -s tst -p "test_options.py" -v` (штатное окружение выше) | rc=0, **`Ran 30 tests … OK (skipped=1)`**; единственный skip — существующий glibc-only `test_non_utf8_and_unknown_locales_warn`, не мой |
| `python3 -m unittest discover -s tst -p "test_config.py" -v` (штатное окружение выше) | rc=0, **`Ran 34 tests … OK`**, включая `ExampleConfigParityTest` |
| `./build -k test_suite test_suite_prod_parser` | rc=1, `18 node(s) failed, 2 requested target(s) broken` — ровно как в эталоне |
| `python3 tst/pretty_binary_branding.py .build/pt` | **rc=0** |
| `python3 tst/pretty_binary_branding.py .build/st` | **rc=1** — отрицательный контроль сработал (запрещённая подстрока найдена) |

**Поимённая сверка красных с эталоном.**
`grep -E "^(FAIL|ERROR):" /tmp/qa1-suite.log | sort -u > /tmp/qa1-reds.txt`;
`diff /tmp/lg-baseline-2026-12-11/reds.txt /tmp/qa1-reds.txt` → **пусто, списки побайтово
равны**: 13 унаследованных font/bitmap/symbol environment-IDs (cozette/spleen strikes,
synthesized symbols, color ZWJ, font resolver). Новых красных нет; `login`/`options`/`config`
среди красных нет. Новый тест зелёный внутри обоих режимов набора (`… ok` в TS- и TP-группах,
строки 2658 и 13265 лога). Числа между режимами не сравнивались; эталон снят тем же режимом
на том же базовом коммите.

### Поимённые критерии брифа

- **«Текст честно описывает false/desktop/override»** — напечатанная строка обоих брендов
  приведена выше; проверена тестом `test_login_help_names_the_desktop_default_and_the_explicit_override`
  (зелёный) и глазами по `-help` обоих бинарников.
- **«Учтён generic suffix и desktop-корректировка»** — колонка `hardDefault` и `printUsage()`
  не тронуты (diff в одну строку таблицы); хвост `(default: false)` печатается и назван
  премиссой теста; desktop-корректировка разбора (`options.cpp:1651-1654`) не менялась.
- **«Кратко, в стиле остальных helpDescr, бренд-нейтрально»** — одна строка таблицы, ASCII;
  `pretty_binary_branding.py` зелёный на `pt` (rc=0) при сработавшем отрицательном контроле на `st` (rc=1).
- **«Тест с доказанной чувствительностью»** — цикл красный→зелёный→мутация-красная→откат-зелёный,
  наблюдатель назван поимённо и был зелёным до мутации (раздел выше).
- **«Ни один существующий тест не удалён/не skip-нут»** — diff только добавляет тест;
  `OK: 1128` unit_tests совпадает с эталоном, состав питоновского набора вырос ровно на 1.
- **«Полная проверка»** — таблица выше, все команды брифа исполнены, `EXIT=148` распознан
  циклом перезапуска (не понадобился), итоговая строка `OK: N` проверена, а не только код возврата.
- **«Сторож чётности конфигов»** — `test_config.py` 34/34 OK; правка обоих toml не потребовалась
  (обоснование в разделе изменённых файлов).

## Что осталось за рамками / незакрытые ограничения

- **Linux/libstdc++ локально не проверен** (класс QA-2): `arch-mac` в этой сессии не
  использовался. Правка — строковый литерал в общем коде, риск низкий, но по правилам
  репозитория локальный macOS-build не доказательство Linux; компенсирующий gate — зелёный
  PR CI после сведения ветки командиром.
- **Реальный Finder/Dock launch не исполнялся** — поведение не менялось, только текст;
  семантика desktop-default закрыта существующими C++ тестами T3 (зелёные в `OK: 1128`).
- **Скриншоты не делались** (текстовая правка; правило приватности CLAUDE.md).
- Push/PR не делались по брифу — ветку сведёт командир.

## Как откатить

`git revert be9c6656 311dd612` (или revert ветки при сведении). Миграций нет, флаг не нужен;
поведение разбора правкой не менялось, откат чисто текстовый.

## Риски и точки внимания для ревьюера

- Смотреть одну строку `options.cpp:110`: текст должен остаться согласованным с README
  (абзац про `-login`) и `# CLI:`-комментариями обоих toml — все три места теперь говорят
  одно и то же; при будущей смене политики login править их синхронно.
- Хвост `(default: false)` в конце строки намеренно оставлен generic-механизмом: текст
  явно называет `false` hard default обычного запуска, противоречия нет.

## Обнаружено

- Worktree, выданный под задачу, стоял на докладном коммите `7507ba0d`, а не на `master`;
  база `c80b66f6` из брифа разруливается созданием ветки от явного SHA — `git checkout -b … c80b66f6`.
- Холодная сборка в свежем worktree на этой машине заняла ~2 минуты (433 узла до тестовых
  бинарников), полная пересборка после `--clear` на тёплом CAS этого же дерева — ~3 минуты
  (352 узла): CAS per-tree, общий с главным деревом не используется, главное дерево при
  этом не трогается.
