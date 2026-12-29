/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#include "options.h"

#include "brand.h"

#if defined(__APPLE__)
#include "settings_store.h"
#include "toml.h"

#include <lib/vterm/fatal.h>
#include <std/alg/defer.h>
#include <std/sym/s_map.h>
#endif

#include <std/sys/fd.h>
#include <std/lib/buffer.h>
#include <std/mem/obj_pool.h>
#include <std/str/builder.h>
#include <std/sys/throw.h>
#include <std/tst/ut.h>

#include <cstring>
#include <stdlib.h>
#include <unistd.h>

using namespace stl;

namespace {

    // Creates a temp config file with the given TOML body and returns its
    // path, still owned by the StringBuilder so the caller can hand its
    // cStr() straight to argv. Mirrors the mkstemp() pattern already used
    // by std/sys/mem_fd.cpp. The caller must unlink() the path when done.
    void writeTempConfig(StringBuilder& path, StringView text) {
        const char* directory = getenv("TMPDIR");
        path << StringView(directory != nullptr ? directory : "/tmp") << StringView(u8"/options_ut_config.XXXXXX");
        const int fd = mkstemp(path.cStr());
        STD_INSIST(fd >= 0);
        const ssize_t written = ::write(fd, text.data(), text.length());
        STD_INSIST(written == (ssize_t)(text.length()));
        ::close(fd);
    }

    // Writes text to a fresh temp file and hands back its path.
    static Buffer writeTempConfig(StringView text) {
        const char* tmp = getenv("TMPDIR");
        Buffer path;
        if (tmp != nullptr && tmp[0] != '\0') {
            path.append(tmp, strlen(tmp));
        } else {
            path.append("/tmp", 4);
        }
        const StringView suffix = StringView(u8"/options-ut-XXXXXX");
        path.append(suffix.data(), suffix.length());
        const int raw = mkstemp(path.cStr());
        STD_INSIST(raw >= 0);
        FD file(raw);
        file.write(text.data(), text.length());
        close(raw);
        return path;
    }

#if defined(__APPLE__)
    const Options& optionsFromToml(ObjPool& pool, StringView text, bool desktop = false) {
        Buffer path = writeTempConfig(text);
        STD_DEFER { unlink(path.cStr()); };
        char program[] = "st";
        char config[] = "-config";
        char* argv[] = {program, config, path.cStr(), nullptr};
        const auto* opts = Options::create(pool, *Brand::generic(), argv, 3, OptionsLoad::Reload, desktop);
        STD_INSIST(opts->configPath == StringView(path));
        return *opts;
    }

    struct SettingsFields {
        ObjPool::Ref pool = ObjPool::fromMemory();
        Vector<SettingInfo> infos;
        SymbolMap<const SettingInfo*> fields{pool.mutPtr()};

        SettingsFields() {
            collectSettings(infos);
            for (const auto& info : infos) {
                if (info.help.empty() || fields.find(info.key)) {
                    raiseError(StringView(u8"Missing help or duplicate setting: "), info.key);
                }
                fields.insert(info.key, &info);
            }
        }

        SettingValue check(const Options& opts, StringView key, SettingKind kind, StringView expected, StringView choices = {}) const {
            const auto* info = fields.find(key);
            STD_INSIST(info != nullptr);
            StringBuilder out;
            const auto value = settingValue(opts, **info, out);
            if (value.kind != kind || value.choices != choices || StringView(out) != expected) {
                raiseError(key, StringView(u8": unexpected control or value, expected '"), expected, StringView(u8"', got '"), StringView(out), StringView(u8"'"));
            }
            return value;
        }
    };

    struct AssignmentSink final: TomlSink {
        size_t errorLine = 0;
        bool tomlTable(const StringView*, size_t, bool) override { return true; }
        bool tomlKey(const StringView*, size_t) override { return true; }
        bool tomlScalar(TomlType, StringView) override { return true; }
        bool tomlArrayBegin() override { return true; }
        bool tomlArrayEnd() override { return true; }
        bool tomlInlineTableBegin() override { return true; }
        bool tomlInlineTableEnd() override { return true; }
        void tomlError(size_t line, StringView) override { errorLine = line; }
    };
#endif

}

STD_TEST_SUITE(Options) {
    STD_TEST(SnippetArraysKeepOrderDuplicateNamesAndCommandBytes) {
        auto pool = ObjPool::fromMemory();
        Buffer config = writeTempConfig(StringView(u8"snippet = [\" build =  echo A=B \", \"build=echo second\"]\n"));
        char program[] = "st";
        char configFlag[] = "-config";
        char* argv[] = {program, configFlag, config.cStr(), nullptr};

        Options* const options = Options::create(*pool, *Brand::generic(), argv, 3);
        unlink(config.cStr());

        STD_INSIST(options->snippets.length() == 2);
        STD_INSIST(options->snippets[0].name == StringView(u8"build"));
        STD_INSIST(options->snippets[0].command == StringView(u8"  echo A=B "));
        STD_INSIST(options->snippets[1].name == StringView(u8"build"));
        STD_INSIST(options->snippets[1].command == StringView(u8"echo second"));
    }

    STD_TEST(RepeatedCommandLineSnippetsReplaceConfigAndOwnTheirStorage) {
        auto pool = ObjPool::fromMemory();
        Buffer config = writeTempConfig(StringView(u8"snippet = [\"configured=echo config\", \"other=echo other\"]\n"));
        char program[] = "st";
        char configFlag[] = "-config";
        char snippetFlag[] = "-snippet";
        char first[] = "first=echo one";
        char second[] = "second=echo two";
        char* argv[] = {program, configFlag, config.cStr(), snippetFlag, first, snippetFlag, second, nullptr};

        Options* const options = Options::create(*pool, *Brand::generic(), argv, 7);
        unlink(config.cStr());
        memset(first, 'x', sizeof(first) - 1);
        memset(second, 'y', sizeof(second) - 1);

        STD_INSIST(options->snippets.length() == 2);
        STD_INSIST(options->snippets[0].name == StringView(u8"first"));
        STD_INSIST(options->snippets[0].command == StringView(u8"echo one"));
        STD_INSIST(options->snippets[1].name == StringView(u8"second"));
        STD_INSIST(options->snippets[1].command == StringView(u8"echo two"));
    }

    STD_TEST(SnippetArraysReplaceImportsAndAnEmptyArrayClearsThem) {
        Buffer imported = writeTempConfig(StringView(u8"snippet = [\"imported=echo imported\", \"extra=echo extra\"]\n"));
        const StringView replacements[] = {
            StringView(), StringView(u8"snippet = [\"local=echo local\"]\n"), StringView(u8"snippet = []\n"),
        };
        for (size_t index = 0; index < 3; ++index) {
            auto pool = ObjPool::fromMemory();
            StringBuilder body;
            body << StringView(u8"import = [\"") << StringView(imported) << StringView(u8"\"]\n") << replacements[index];
            Buffer config = writeTempConfig(StringView(body));
            char program[] = "st";
            char configFlag[] = "-config";
            char* argv[] = {program, configFlag, config.cStr(), nullptr};

            Options* const options = Options::create(*pool, *Brand::generic(), argv, 3);
            unlink(config.cStr());

            STD_INSIST(options->snippets.length() == 2 - index);
            if (index == 0) {
                STD_INSIST(options->snippets[0].name == StringView(u8"imported"));
                STD_INSIST(options->snippets[0].command == StringView(u8"echo imported"));
                STD_INSIST(options->snippets[1].name == StringView(u8"extra"));
                STD_INSIST(options->snippets[1].command == StringView(u8"echo extra"));
            } else if (index == 1) {
                STD_INSIST(options->snippets[0].name == StringView(u8"local"));
                STD_INSIST(options->snippets[0].command == StringView(u8"echo local"));
            }
        }
        unlink(imported.cStr());
    }

    STD_TEST(MalformedSnippetPairsHaveTheNameCommandDiagnostic) {
        const StringView invalid[] = {
            StringView(u8""), StringView(u8"name"), StringView(u8"=echo ok"),
            StringView(u8" \t =echo ok"), StringView(u8"name="), StringView(u8"name= \t "),
        };
        for (const StringView text : invalid) {
            auto pool = ObjPool::fromMemory();
            Buffer value(text);
            char program[] = "st";
            char configFlag[] = "-config";
            char emptyConfig[] = "/dev/null";
            char snippetFlag[] = "-snippet";
            char* argv[] = {program, configFlag, emptyConfig, snippetFlag, value.cStr(), nullptr};
            bool threw = false;
            try {
                Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);
            } catch (Exception& error) {
                threw = true;
                STD_INSIST(error.description().search(StringView(u8"-snippet: expected name=command with nonempty name and command")) != nullptr);
            }
            STD_INSIST(threw);
        }
    }

    STD_TEST(SnippetCommandControlsHaveTheOneLineDiagnostic) {
        const u8 controls[] = {
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07,
            0x08, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
            0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17,
            0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x7f,
        };
        static constexpr u8 hex[] = u8"0123456789abcdef";
        for (const u8 control : controls) {
            u8 escaped[] = u8"echo\\u0000hidden";
            escaped[8] = hex[control >> 4];
            escaped[9] = hex[control & 0x0f];
            auto pool = ObjPool::fromMemory();
            StringBuilder body;
            body << StringView(u8"snippet = [\"bad=") << StringView(escaped) << StringView(u8"\"]\n");
            Buffer config = writeTempConfig(StringView(body));
            char program[] = "st";
            char configFlag[] = "-config";
            char* argv[] = {program, configFlag, config.cStr(), nullptr};
            bool threw = false;
            try {
                Options::create(*pool, *Brand::generic(), argv, 3, OptionsLoad::Reload);
            } catch (Exception& error) {
                threw = true;
                STD_INSIST(error.description().search(StringView(u8"-snippet: command must be one line without terminal control characters")) != nullptr);
            }
            unlink(config.cStr());
            STD_INSIST(threw);
        }
    }

#if defined(__APPLE__)
    STD_TEST(EveryPublicSettingHasOneEditableRowInItsSection) {
        SettingsFields model;
        const Options& opts = optionsFromToml(*model.pool, u8"");
        StringBuilder out;
        size_t row = 0;
        const auto section = [&](StringView name, StringView expected) {
            StringBuilder keys;
            while (row < settingRowCount && settingRows[row].section == name) {
                const auto key = settingRows[row++].key;
                const auto* info = model.fields.find(key);
                if (!info) {
                    raiseError(StringView(u8"Missing setting or repeated row: "), key);
                }
                const auto kind = settingValue(opts, **info, out).kind;
                if (kind == SettingKind::Unavailable || (*info)->flag != (kind == SettingKind::Flag)) {
                    raiseError(StringView(u8"Wrong control for "), key);
                }
                model.fields.erase(key);
                if (!keys.empty()) {
                    keys << StringView(u8" ");
                }
                keys << key;
            }
            if (StringView(keys) != expected) {
                raiseError(name, StringView(u8" has unexpected rows: "), StringView(keys));
            }
        };
        section(u8"Appearance", u8"colorScheme font fontsize optical soft boldColors backgroundOpacity sidebarOpacity backgroundBlur syncColors sidebarColor bg fg cr rv showWraps unicodeWidths");
        section(u8"Window & Tabs", u8"tabs tabBar panes layeredWindow autoHideChrome transparentTitlebar no-decorations border geometry title titleFallback "
                                 u8"maximized fullscreen sidebarWidth sidebarTabTint sidebarTabColor sidebarTabOpacity panelGap panelRadius paneDividerWidth paneDividerColor");
        section(u8"Behavior", u8"shell directory login shellIntegration promptEditor naturalEditing altScroll autoCopy altSendsEscape modifyOtherKeys kittyCtrlBaseLayout saveLines "
                             u8"remap uriScheme allowOsc52Read allowWindowOps osc52Select verbose bookmarksFile cloneDirectory teleportLogin dump");
        section(u8"Snippets", u8"snippet");
        section(u8"Quick Terminal", u8"quick quickHotkey quickGeometry quickCornerRadius quickRememberFrame quickFullscreenHotkey quickCompanion");
        section(u8"Palette", u8"color0 color1 color2 color3 color4 color5 color6 color7 color8 color9 color10 color11 color12 color13 color14 color15");
        STD_INSIST(row == settingRowCount);
        if (const auto* extra = model.fields.any()) {
            raiseError(StringView(u8"Unexpected public setting: "), (*extra)->key);
        }
        STD_INSIST(settingValue(opts, {u8"color16", {}, false}, out).kind == SettingKind::Unavailable);
    }

    STD_TEST(SyncColorsDerivesReadableUpperGlassAndTextFromLowerGlass) {
        SettingsFields model;
        // Dark lower glass: upper glass stays dark, text is light and readable.
        const auto& darkOpts = optionsFromToml(*model.pool, u8"syncColors = true\nsidebarColor = '#1e2430'\n");
        STD_INSIST(darkOpts.syncColors);
        STD_INSIST(darkOpts.vt.bg.red < darkOpts.sidebarColor.red);
        STD_INSIST(darkOpts.vt.fg.red > 200 && darkOpts.vt.fg.green > 200 && darkOpts.vt.fg.blue > 200);

        // Light lower glass: upper glass stays light, text is dark and readable.
        const auto& lightOpts = optionsFromToml(*model.pool, u8"syncColors = true\nsidebarColor = '#e8edf5'\n");
        STD_INSIST(lightOpts.syncColors);
        STD_INSIST(lightOpts.vt.bg.red >= lightOpts.sidebarColor.red);
        STD_INSIST(lightOpts.vt.fg.red < 60 && lightOpts.vt.fg.green < 60 && lightOpts.vt.fg.blue < 60);

        // Saturated mid-tone lower glass (#00ad00): upper glass deepens and text is bright readable white.
        const auto& vividOpts = optionsFromToml(*model.pool, u8"syncColors = true\nsidebarColor = '#00ad00'\n");
        STD_INSIST(vividOpts.syncColors);
        STD_INSIST(vividOpts.vt.bg.green < vividOpts.sidebarColor.green);
        STD_INSIST(vividOpts.vt.fg.red > 220 && vividOpts.vt.fg.green > 220 && vividOpts.vt.fg.blue > 220);
    }

    STD_TEST(SettingsShowConfiguredValuesBeforeRuntimeOverrides) {
        SettingsFields model;
        const auto& opts = optionsFromToml(*model.pool,
            u8"tabs = false\ntabBar = 'sidebar'\nlogin = false\nunicodeWidths = 0\n"
            u8"colorScheme = 'Classic'\ncolor1 = '#0ACDEF'\ncolor10 = '#234'\ncolor15 = 'ba0123'\n"
            u8"rv = true\nbg = '#123456'\nfg = '#abcdef'\ncr = '#F06'\nsidebarColor = '#234567'\n"
            u8"backgroundBlur = true\ntitleFallback = 'none'\nosc52Select = 'clipboard'\n"
            u8"allowOsc52Read = true\naltSendsEscape = false\nno-decorations = true\n"
            u8"title = 'Notes #1'\ngeometry = '124x39'\nquickGeometry = '82%x560+17+9%'\n"
            u8"font = ['Mono', 'Fallback 2']\nremap = ['ctrl+b=ctrl+d', 'ctrl+h=left']\nuriScheme = ['ssh', 'Git']\n", true);
        STD_INSIST(!opts.sidebarTabs && opts.vt.bg.red == 0xab && opts.vt.fg.red == 0x12);
        model.check(opts, u8"tabs", SettingKind::Flag, u8"false");
        model.check(opts, u8"login", SettingKind::Flag, u8"false");
        model.check(opts, u8"rv", SettingKind::Flag, u8"true");
        model.check(opts, u8"allowOsc52Read", SettingKind::Flag, u8"true");
        model.check(opts, u8"altSendsEscape", SettingKind::Flag, u8"false");
        model.check(opts, u8"no-decorations", SettingKind::Flag, u8"true");
        model.check(opts, u8"unicodeWidths", SettingKind::Integer, u8"0");
        model.check(opts, u8"tabBar", SettingKind::Choice, u8"sidebar", u8"top,sidebar");
        model.check(opts, u8"backgroundBlur", SettingKind::Choice, u8"blur", u8"off,blur,glass");
        model.check(opts, u8"titleFallback", SettingKind::Choice, u8"none", u8"process,none");
        model.check(opts, u8"osc52Select", SettingKind::Choice, u8"clipboard", u8"primary,clipboard");
        model.check(opts, u8"colorScheme", SettingKind::Choice, u8"classic");
        model.check(opts, u8"bg", SettingKind::Color, u8"#123456");
        model.check(opts, u8"fg", SettingKind::Color, u8"#abcdef");
        model.check(opts, u8"cr", SettingKind::Color, u8"#ff0066");
        model.check(opts, u8"color1", SettingKind::Color, u8"#0acdef");
        model.check(opts, u8"color10", SettingKind::Color, u8"#223344");
        model.check(opts, u8"color15", SettingKind::Color, u8"#ba0123");
        model.check(opts, u8"sidebarColor", SettingKind::Color, u8"#234567");
        model.check(opts, u8"sidebarTabColor", SettingKind::Color, u8"");
        model.check(opts, u8"title", SettingKind::Text, u8"Notes #1");
        model.check(opts, u8"geometry", SettingKind::Text, u8"124x39");
        model.check(opts, u8"quickGeometry", SettingKind::Text, u8"82%x560+17+9%");
        model.check(opts, u8"font", SettingKind::List, u8"Mono\nFallback 2");
        model.check(opts, u8"remap", SettingKind::List, u8"ctrl+b=ctrl+d\nctrl+h=left");
        model.check(opts, u8"uriScheme", SettingKind::List, u8"ssh\nGit");
    }

    STD_TEST(IntegerSettingsExposeBothLimitsAndTheirOwnDecimalValues) {
        SettingsFields model;
        const struct {
            StringView key;
            int values[3]; // Minimum, distinct interior value, maximum.
        } limits[] = {
            {u8"border", {0, 3, 3000}}, {u8"paneDividerWidth", {0, 4, 3000}},
            {u8"sidebarWidth", {1, 245, 3000}}, {u8"fontsize", {1, 19, 255}},
            {u8"soft", {-1, 7, 100}}, {u8"backgroundOpacity", {0, 80, 100}},
            {u8"sidebarTabTint", {0, 61, 100}}, {u8"sidebarOpacity", {0, 48, 100}},
            {u8"sidebarTabOpacity", {0, 23, 100}}, {u8"panelGap", {0, 9, 100}},
            {u8"panelRadius", {0, 14, 100}}, {u8"quickCornerRadius", {0, 37, 1000}},
            {u8"saveLines", {0, 3210, 50000}}, {u8"unicodeWidths", {0, 15, 99}},
            {u8"modifyOtherKeys", {0, 1, 2}},
        };
        for (size_t column = 0; column < 3; ++column) {
            StringBuilder text;
            text << StringView(u8"backgroundBlur = 'off'\n");
            for (const auto& field : limits) {
                text << field.key << StringView(u8" = ") << field.values[column] << endL;
            }
            const auto& opts = optionsFromToml(*model.pool, text);
            for (const auto& field : limits) {
                StringBuilder expected;
                expected << field.values[column];
                const auto value = model.check(opts, field.key, SettingKind::Integer, expected);
                if (value.min != field.values[0] || value.max != field.values[2]) {
                    raiseError(StringView(u8"Incorrect limits for "), field.key);
                }
            }
        }
    }

    STD_TEST(ModifyOtherKeysStillClampsInTheOptionsParser) {
        auto pool = ObjPool::fromMemory();
        STD_INSIST(optionsFromToml(*pool, u8"modifyOtherKeys = -1").vt.modifyOtherKeys == 0);
        STD_INSIST(optionsFromToml(*pool, u8"modifyOtherKeys = 3").vt.modifyOtherKeys == 2);
    }

    STD_TEST(CommandLineKeysOwnCanonicalNamesOnceAndStopAtTheCommand) {
        auto pool = ObjPool::fromMemory();
        Buffer path = writeTempConfig(u8"optical = true\ntitle = 'config'\n");
        STD_DEFER { unlink(path.cStr()); };
        char program[] = "st", config[] = "-config", border[] = "-bor", width[] = "8", optical[] = "+optical";
        char resource[] = "-allowWindowOps", enabled[] = "true", font[] = "-font", first[] = "First", second[] = "Second";
        char execute[] = "-e", command[] = "echo", title[] = "-title", ignored[] = "child";
        char* argv[] = {program, config, path.cStr(), border, width, optical, resource, enabled, font, first, font, second, execute, command, title, ignored, nullptr};
        const auto* opts = Options::create(*pool, *Brand::generic(), argv, 16, OptionsLoad::Reload);
        resource[1] = 'X';
        STD_INSIST(opts->border == 8 && !opts->optical && opts->vt.allowWindowOps);
        STD_INSIST(opts->fontnames.length() == 2 && opts->fontnames[0] == u8"First" && opts->fontnames[1] == u8"Second");
        STD_INSIST(opts->vt.title == u8"config" && argv[1] == execute && argv[3] == title);
        const StringView keys[] = {u8"config", u8"border", u8"optical", u8"allowWindowOps", u8"font"};
        STD_INSIST(opts->commandLineKeys.length() == sizeof(keys) / sizeof(keys[0]));
        for (const auto key : keys) {
            size_t count = 0;
            for (const auto actual : opts->commandLineKeys) {
                count += actual == key;
            }
            STD_INSIST(count == 1);
        }
    }

    STD_TEST(ConfigFingerprintUsesUnexpandedMainFileBytesIncludingEmptyFiles) {
        auto pool = ObjPool::fromMemory();
        Buffer base = writeTempConfig(u8"border = 9\n");
        STD_DEFER { unlink(base.cStr()); };
        StringBuilder text;
        text << StringView(u8"import = [");
        tomlString(base, text);
        text << StringView(u8"]\r\n# ${HOME} ${TMPDIR} ${PATH}");
        const auto& opts = optionsFromToml(*pool, text);
        STD_INSIST(opts.border == 9);
        STD_INSIST(opts.configFilePresent && opts.configFileHash == StringView(text).hash64());
        const auto& empty = optionsFromToml(*pool, u8"");
        STD_INSIST(empty.configFilePresent && empty.configFileHash == StringView(u8"").hash64());
    }

    STD_TEST(TomlAssignmentsSpanTheOriginalBytesAndOnlyFlagInternalComments) {
        AssignmentSink sink;
        const StringView before = u8"\ufefftitle = '''line one\r\nfont = 'shadow'\r\n'''\r\n";
        const StringView key = u8"  \"fo\\u006et\" =\t ";
        const StringView value = u8"[\r\n  'A]#', # keep\r\n  'B',\r\n]";
        const StringView tail = u8"  # after\r\n";
        StringBuilder text;
        text << before << key << value << tail << StringView(u8"  [[symbolFont]]\r\nfont = 'nested'");
        TomlAssignment list{u8"font"};
        STD_INSIST(parseToml(text, sink, &list));
        STD_INSIST(list.found && !list.conflict && list.commented);
        STD_INSIST(list.lineNumber == 4 && list.lineBegin == before.length());
        STD_INSIST(list.valueBegin == before.length() + key.length());
        STD_INSIST(list.valueEnd == list.valueBegin + value.length());
        STD_INSIST(list.insertAt == list.valueEnd + tail.length());

        const StringView plain = u8"\ufeff\tfont = ['#]',\n 'B'] # outside";
        TomlAssignment clean{u8"font"};
        STD_INSIST(parseToml(plain, sink, &clean));
        STD_INSIST(clean.found && !clean.commented && !clean.conflict);
        STD_INSIST(clean.lineBegin == 3 && clean.lineNumber == 1 && clean.insertAt == plain.length());
        STD_INSIST(clean.valueEnd == plain.length() - StringView(u8" # outside").length());

        const StringView nested = u8"font = { font = ['nested'], id = 1 }";
        TomlAssignment table{u8"font"};
        STD_INSIST(parseToml(nested, sink, &table));
        STD_INSIST(table.found && !table.conflict && !table.commented);
        STD_INSIST(table.valueBegin == StringView(u8"font = ").length() && table.valueEnd == nested.length());
    }

    STD_TEST(TomlAssignmentConflictsAreConfinedToTheDecodedRootPath) {
        AssignmentSink sink;
        const StringView conflicts[] = {
            u8"font = 'A'\n\"f\\u006fnt\" = 'B'", u8"'font'.family = 'A'",
            u8"[font.style]", u8"[other]\n[['font']]",
        };
        for (const auto text : conflicts) {
            TomlAssignment assignment{u8"font"};
            STD_INSIST(parseToml(text, sink, &assignment) && assignment.conflict);
        }
        const StringView root = u8"other = { font = 'inline' }\n# font = 'comment'\n";
        StringBuilder text;
        text << root << StringView(u8"\t[otherTable]\nfont = 'nested'");
        TomlAssignment absent{u8"font"};
        STD_INSIST(parseToml(text, sink, &absent));
        STD_INSIST(!absent.found && !absent.conflict && absent.insertAt == root.length());
        TomlAssignment invalid{u8"font"};
        STD_INSIST(!parseToml(u8"font = 'A'\nbad = broken", sink, &invalid));
        STD_INSIST(sink.errorLine == 2);
    }
#endif
    STD_TEST(SymbolFontTablesParseFromConfig) {
        auto pool = ObjPool::fromMemory();
        Buffer config = writeTempConfig(StringView(
            u8"font = [\"main\"]\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = \"pictograms\"\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = \"arrows\"\n"
            u8"first = 0x2190\n"
            u8"last = 0x21FF\n"
        ));
        char program[] = "st";
        char configOption[] = "-config";
        char* argv[] = {program, configOption, config.cStr(), nullptr};

        Options* const options = Options::create(*pool, *Brand::generic(), argv, 3);

        // A rangeless entry claims the three Private Use Areas.
        STD_INSIST(options->symbolFonts.length() == 4);
        STD_INSIST(options->symbolFonts[0].font == StringView(u8"pictograms"));
        STD_INSIST(options->symbolFonts[0].first == 0xE000);
        STD_INSIST(options->symbolFonts[0].last == 0xF8FF);
        STD_INSIST(options->symbolFonts[1].first == 0xF0000);
        STD_INSIST(options->symbolFonts[1].last == 0xFFFFD);
        STD_INSIST(options->symbolFonts[2].first == 0x100000);
        STD_INSIST(options->symbolFonts[2].last == 0x10FFFD);
        STD_INSIST(options->symbolFonts[3].font == StringView(u8"arrows"));
        STD_INSIST(options->symbolFonts[3].first == 0x2190);
        STD_INSIST(options->symbolFonts[3].last == 0x21FF);
        unlink(config.cStr());
    }

    // The command palette's tables: an app's name, command and dir; an
    // env's name, every other key a variable. An entry without what it
    // needs, or with a value that is not a string, is dropped whole, and
    // a symbolFont table after them still reads.
    STD_TEST(PaletteAppAndEnvTablesParseFromConfig) {
        auto pool = ObjPool::fromMemory();
        Buffer config = writeTempConfig(StringView(
            u8"cloneDirectory = \"~/src\"\n"
            u8"\n"
            u8"[[app]]\n"
            u8"name = \"lazygit\"\n"
            u8"command = \"lazygit\"\n"
            u8"dir = \"~/p\"\n"
            u8"\n"
            u8"[[app]]\n"
            u8"name = \"no command\"\n"
            u8"\n"
            u8"[[env]]\n"
            u8"name = \"prod\"\n"
            u8"AWS_PROFILE = \"prod\"\n"
            u8"KUBECONFIG = \"~/.kube/eu\"\n"
            u8"\n"
            u8"[[env]]\n"
            u8"name = \"bad\"\n"
            u8"N = 5\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = \"after\"\n"
        ));
        char program[] = "st";
        char configOption[] = "-config";
        char* argv[] = {program, configOption, config.cStr(), nullptr};

        Options* const options = Options::create(*pool, *Brand::generic(), argv, 3);

        STD_INSIST(options->paletteApps.length() == 1);
        STD_INSIST(options->paletteApps[0].name == StringView(u8"lazygit") && options->paletteApps[0].command == StringView(u8"lazygit") && options->paletteApps[0].directory == StringView(u8"~/p"));
        STD_INSIST(options->paletteEnvs.length() == 1);
        STD_INSIST(options->paletteEnvs[0].name == StringView(u8"prod"));
        STD_INSIST(options->paletteEnvs[0].variables == StringView(u8"AWS_PROFILE=prod\nKUBECONFIG=~/.kube/eu\n"));
        STD_INSIST(options->symbolFonts.length() == 3 && options->symbolFonts[0].font == StringView(u8"after"));
        STD_INSIST(options->cloneDirectory == StringView(u8"~/src"));
        STD_INSIST(options->teleportLogin.empty());
        unlink(config.cStr());
    }

    STD_TEST(SymbolFontDropsHalfUnderstoodEntries) {
        auto pool = ObjPool::fromMemory();
        Buffer config = writeTempConfig(StringView(
            u8"[[symbolFont]]\n"
            u8"font = \"half\"\n"
            u8"first = 0xE000\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = \"inverted\"\n"
            u8"first = 10\n"
            u8"last = 5\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"glyph = \"typo\"\n"
            u8"font = \"typoed\"\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = 5\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"first = 65\n"
            u8"last = 90\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = \"good\"\n"
            u8"first = 65\n"
            u8"last = 90\n"
        ));
        char program[] = "st";
        char configOption[] = "-config";
        char* argv[] = {program, configOption, config.cStr(), nullptr};

        Options* const options = Options::create(*pool, *Brand::generic(), argv, 3);

        STD_INSIST(options->symbolFonts.length() == 1);
        STD_INSIST(options->symbolFonts[0].font == StringView(u8"good"));
        STD_INSIST(options->symbolFonts[0].first == 65);
        STD_INSIST(options->symbolFonts[0].last == 90);
        unlink(config.cStr());
    }

    // Every base parseCodepoint accepts, and every malformed shape the
    // sink warns about without aborting the rest of the config.
    STD_TEST(SymbolFontCodepointBasesAndMalformedShapes) {
        auto pool = ObjPool::fromMemory();
        Buffer config = writeTempConfig(StringView(
            u8"[[symbolFont]]\n"
            u8"font = \"octal\"\n"
            u8"first = 0o100\n"
            u8"last = 0o101\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = \"binary\"\n"
            u8"first = 0b1000001\n"
            u8"last = 0b1000010\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = \"plus\"\n"
            u8"first = +65\n"
            u8"last = +90\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = \"upper\"\n"
            u8"first = 0xE000\n"
            u8"last = 0xE0FF\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = \"grouped\"\n"
            u8"first = 0xE_000\n"
            u8"last = 70\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = \"overflowing\"\n"
            u8"first = 9999999999\n"
            u8"last = 70\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = \"listed\"\n"
            u8"first = [65]\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"font = { name = \"tabled\" }\n"
            u8"\n"
            u8"[[symbolFont]]\n"
            u8"dotted.key = 1\n"
            u8"font = \"dotted\"\n"
            u8"\n"
            u8"[symbolFont]\n"
            u8"font = \"single-table\"\n"
        ));
        char program[] = "st";
        char configOption[] = "-config";
        char* argv[] = {program, configOption, config.cStr(), nullptr};

        Options* const options = Options::create(*pool, *Brand::generic(), argv, 3);

        STD_INSIST(options->symbolFonts.length() == 4);
        STD_INSIST(options->symbolFonts[0].font == StringView(u8"octal"));
        STD_INSIST(options->symbolFonts[0].first == 0100);
        STD_INSIST(options->symbolFonts[0].last == 0101);
        STD_INSIST(options->symbolFonts[1].font == StringView(u8"binary"));
        STD_INSIST(options->symbolFonts[1].first == 65);
        STD_INSIST(options->symbolFonts[1].last == 66);
        STD_INSIST(options->symbolFonts[2].font == StringView(u8"plus"));
        STD_INSIST(options->symbolFonts[2].first == 65);
        STD_INSIST(options->symbolFonts[2].last == 90);
        STD_INSIST(options->symbolFonts[3].font == StringView(u8"upper"));
        STD_INSIST(options->symbolFonts[3].first == 0xE000);
        STD_INSIST(options->symbolFonts[3].last == 0xE0FF);
        unlink(config.cStr());
    }

    STD_TEST(CreatedInstancesOwnTheirParsedLists) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char font[] = "-font";
        char firstName[] = "first-font";
        char secondName[] = "second-font";
        char* firstArgv[] = {program, config, emptyConfig, font, firstName, nullptr};
        char* secondArgv[] = {program, config, emptyConfig, font, secondName, nullptr};

        Options* const first = Options::create(*pool, *Brand::generic(), firstArgv, 5);
        Options* const second = Options::create(*pool, *Brand::generic(), secondArgv, 5);

        STD_INSIST(first->fontnames.length() == 1);
        STD_INSIST(second->fontnames.length() == 1);
        STD_INSIST(first->fontnames[0] == StringView(u8"first-font"));
        STD_INSIST(second->fontnames[0] == StringView(u8"second-font"));
        STD_INSIST(firstArgv[1] == nullptr);
        STD_INSIST(secondArgv[1] == nullptr);
    }

    // T8 renamed this from ...DefaultToDisabled: two of the three are
    // still off by default and the titlebar is not.
    // A brand's own default stands in for the table's, and still gives
    // way to the config file and the command line like any default.
    STD_TEST(ABrandsOwnDefaultSitsUnderTheConfigAndTheCommandLine) {
        struct BareBrand final: public Brand {
            StringView displayName() const override {
                return Brand::generic()->displayName();
            }
            StringView executableName() const override {
                return Brand::generic()->executableName();
            }
            StringView identifier() const override {
                return Brand::generic()->identifier();
            }
            StringView fontSizeEnvironment() const override {
                return Brand::generic()->fontSizeEnvironment();
            }
            StringView versionEnvironment() const override {
                return Brand::generic()->versionEnvironment();
            }
            StringView iconData() const override {
                return StringView();
            }
            StringView exampleConfig() const override {
                return StringView();
            }
            const char* defaultFor(StringView option) const override {
                return option == StringView(u8"panes") ? "false" : nullptr;
            }
        } bare;

        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        // Each create() gets its own argv: the parser compacts it in place.
        char* forTable[] = {program, config, emptyConfig, nullptr};
        char* forBrand[] = {program, config, emptyConfig, nullptr};

        // Premise: the table's default is the other value.
        Options* const table = Options::create(*pool, *Brand::generic(), forTable, 3);
        STD_INSIST(table->panes);

        Options* const own = Options::create(*pool, bare, forBrand, 3);
        STD_INSIST(!own->panes);
        // Only the option the brand names moves.
        STD_INSIST(own->tabs == table->tabs);

        Buffer file = writeTempConfig(StringView(u8"panes = true\n"));
        char* fromFile[] = {program, config, file.cStr(), nullptr};
        STD_INSIST(Options::create(*pool, bare, fromFile, 3)->panes);

        char panesFlag[] = "-panes";
        char* fromLine[] = {program, config, emptyConfig, panesFlag, nullptr};
        STD_INSIST(Options::create(*pool, bare, fromLine, 4)->panes);
        unlink(file.cStr());
    }

    STD_TEST(QuickTheTransparentTitlebarAndTheHotkeyTakeTheirDefaults) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char* argv[] = {program, config, emptyConfig, nullptr};

        Options* const opts = Options::create(*pool, *Brand::generic(), argv, 3);

        STD_INSIST(!opts->quick);
        // T8: on by default now, and the two assertions above and below
        // it are what keeps this from reading as "every flag is true".
        STD_INSIST(opts->transparentTitlebar);
        STD_INSIST(opts->quickHotkey == StringView(u8"ctrl+grave"));
    }

    STD_TEST(CommandLineTogglesQuickAndTransparentTitlebar) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char quickFlag[] = "-quick";
        char titlebarFlag[] = "-transparentTitlebar";
        char* argv[] = {program, config, emptyConfig, quickFlag, titlebarFlag, nullptr};

        Options* const opts = Options::create(*pool, *Brand::generic(), argv, 5);

        STD_INSIST(opts->quick);
        STD_INSIST(opts->transparentTitlebar);
        // Untouched by these two flags; still the hard default.
        STD_INSIST(opts->quickHotkey == StringView(u8"ctrl+grave"));
    }

    // -quickHotkey has no chord grammar of its own yet - T1 only checks
    // non-emptiness (options.cpp), the grammar itself is T3's job (plan
    // W3/T3). This documents that contract: garbage is accepted, not
    // rejected, at this layer.
    STD_TEST(CommandLineQuickHotkeyAcceptsAnyNonEmptyText) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char hotkeyFlag[] = "-quickHotkey";
        char hotkeyValue[] = "not a real chord!!";
        char* argv[] = {program, config, emptyConfig, hotkeyFlag, hotkeyValue, nullptr};

        Options* const opts = Options::create(*pool, *Brand::generic(), argv, 5);

        STD_INSIST(opts->quickHotkey == StringView(u8"not a real chord!!"));
    }

    STD_TEST(EmptyCommandLineQuickHotkeyIsRejected) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char hotkeyFlag[] = "-quickHotkey";
        char hotkeyValue[] = "";
        char* argv[] = {program, config, emptyConfig, hotkeyFlag, hotkeyValue, nullptr};

        bool threw = false;
        try {
            // Reload: Startup would call exit() on this error and take
            // the whole test binary down with it.
            Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);
        } catch (Exception& error) {
            threw = true;
            STD_INSIST(error.description().search(StringView(u8"expected a non-empty chord")) != nullptr);
        }
        STD_INSIST(threw);
    }

    // V3: where the tab bar lives is a named placement. T8 moved the
    // default from the title bar to the sidebar; both names are still
    // spelled out here, so the placement that is *not* the default stays
    // covered - it is the one nothing else in the suite exercises now.
    STD_TEST(TabBarPlacementDefaultsToTheSidebarAndTakesTwoNames) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char flag[] = "-tabBar";

        {
            char* argv[] = {program, config, emptyConfig, nullptr};
            Options* const opts = Options::create(*pool, *Brand::generic(), argv, 3);
            STD_INSIST(opts->sidebarTabs);
        }
        {
            char value[] = "top";
            char* argv[] = {program, config, emptyConfig, flag, value, nullptr};
            Options* const opts = Options::create(*pool, *Brand::generic(), argv, 5);
            STD_INSIST(!opts->sidebarTabs);
        }
        {
            char value[] = "sidebar";
            char* argv[] = {program, config, emptyConfig, flag, value, nullptr};
            Options* const opts = Options::create(*pool, *Brand::generic(), argv, 5);
            STD_INSIST(opts->sidebarTabs);
        }
    }

    // And a name that is neither is refused rather than quietly read as
    // one of them - a misspelt placement that silently meant "top" would
    // look exactly like the feature not working.
    STD_TEST(AnUnknownTabBarPlacementIsRejected) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char flag[] = "-tabBar";
        char value[] = "left";
        char* argv[] = {program, config, emptyConfig, flag, value, nullptr};

        bool threw = false;
        try {
            // Reload: Startup would call exit() on this error and take
            // the whole test binary down with it.
            Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);
        } catch (Exception& error) {
            threw = true;
            STD_INSIST(error.description().search(StringView(u8"expected top or sidebar")) != nullptr);
        }
        STD_INSIST(threw);
    }

    STD_TEST(ConfigFileSetsQuickTransparentTitlebarAndQuickHotkey) {
        auto pool = ObjPool::fromMemory();
        StringBuilder path;
        writeTempConfig(path, StringView(u8"quick = true\ntransparentTitlebar = true\nquickHotkey = \"cmd+space\"\n"));

        char program[] = "st";
        char configFlag[] = "-config";
        char* argv[] = {program, configFlag, path.cStr(), nullptr};

        Options* const opts = Options::create(*pool, *Brand::generic(), argv, 3);

        STD_INSIST(opts->quick);
        STD_INSIST(opts->transparentTitlebar);
        STD_INSIST(opts->quickHotkey == StringView(u8"cmd+space"));

        ::unlink(path.cStr());
    }

    // Priority order lives in OptionsParser::get() (options.cpp): the
    // command line is checked before the config file. '+quick' is an
    // explicit "false" on the command line and must beat a configured
    // "true".
    STD_TEST(CommandLineQuickBeatsConfiguredQuick) {
        auto pool = ObjPool::fromMemory();
        StringBuilder path;
        writeTempConfig(path, StringView(u8"quick = true\n"));

        char program[] = "st";
        char configFlag[] = "-config";
        char plusQuick[] = "+quick";
        char* argv[] = {program, configFlag, path.cStr(), plusQuick, nullptr};

        Options* const opts = Options::create(*pool, *Brand::generic(), argv, 4);

        STD_INSIST(!opts->quick);

        ::unlink(path.cStr());
    }

    // getBool() (options.cpp) only accepts the literal strings "true"
    // and "false"; a config value can carry anything else, unlike the
    // command line's NoArg flags which can only ever produce those two.
    STD_TEST(GarbageBooleanValueInConfigIsRejected) {
        auto pool = ObjPool::fromMemory();
        StringBuilder path;
        writeTempConfig(path, StringView(u8"quick = \"nope\"\n"));

        char program[] = "st";
        char configFlag[] = "-config";
        char* argv[] = {program, configFlag, path.cStr(), nullptr};

        bool threw = false;
        try {
            Options::create(*pool, *Brand::generic(), argv, 3, OptionsLoad::Reload);
        } catch (Exception& error) {
            threw = true;
            STD_INSIST(error.description().search(StringView(u8"-quick: expected true or false")) != nullptr);
        }
        STD_INSIST(threw);

        ::unlink(path.cStr());
    }

    // F9. The divider's two options. The width has a hard default in the
    // table; the colour deliberately has none, so that an unset one is
    // the scheme's rather than a constant - the same shape cr already
    // uses to default to fg.
    // T8. Fifteen defaults changed at once, and before this test nine of
    // them had no observer in this suite at all - the four that did are
    // the four that reddened. One test that names every one of them, so
    // a value edited in optionsTable without anyone meaning to is a red
    // that says which.
    //
    // Asserted against literals rather than against optionsTable, on
    // purpose: reading the table back would agree with itself whatever
    // it said, which is the whole failure this is here to stop.
    STD_TEST(TheFifteenDefaultsTaskEightChose) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char* argv[] = {program, config, emptyConfig, nullptr};

        Options* const opts = Options::create(*pool, *Brand::generic(), argv, 3);

        // The premise: an Options that never ran the parser carries the
        // inert value of each of these, not the product default. If the
        // two ever coincided this test would pass on an instance the
        // parser had not touched.
        Options* const unparsed = pool->make<Options>();
        STD_INSIST(unparsed->backgroundOpacity != opts->backgroundOpacity);
        STD_INSIST(unparsed->sidebarTabs != opts->sidebarTabs);
        STD_INSIST(unparsed->panes != opts->panes);

        STD_INSIST(opts->fontsize == 15);
        STD_INSIST(opts->vt.saveLines == 50000);
        STD_INSIST(opts->naturalEditing);
        STD_INSIST(opts->sidebarTabs);
        STD_INSIST(opts->panes);
        STD_INSIST(opts->autoHideChrome);
        STD_INSIST(opts->transparentTitlebar);
        STD_INSIST(opts->quickRememberFrame);
        STD_INSIST(opts->backgroundBlur == BackdropMode::Glass);
        STD_INSIST(opts->backgroundOpacity == 60);
        STD_INSIST(opts->quickCornerRadius == 12);
        STD_INSIST(opts->paneDividerColor.red == 0x00 && opts->paneDividerColor.green == 0xcd && opts->paneDividerColor.blue == 0x00);
        STD_INSIST(opts->quickGeometry.width.percent && opts->quickGeometry.width.value == 90);
        STD_INSIST(opts->quickGeometry.height.percent && opts->quickGeometry.height.value == 75);
        STD_INSIST(opts->quickGeometry.x.percent && opts->quickGeometry.x.value == 5);
        STD_INSIST(opts->quickGeometry.y.percent && opts->quickGeometry.y.value == 10);
        // colorScheme, by what it puts in the palette rather than by its
        // name: the name is not stored, and the colours are the whole of
        // what choosing a scheme does. Catppuccin Mocha's background.
        STD_INSIST(opts->vt.bg.red == 0x1e && opts->vt.bg.green == 0x1e && opts->vt.bg.blue == 0x2e);
        STD_INSIST(opts->vt.fg.red == 0xcd && opts->vt.fg.green == 0xd6 && opts->vt.fg.blue == 0xf4);
        // uriScheme, the one list among them. mailto and gemini are the
        // two T8 added; nosuch is the control that keeps this from
        // passing on a trie that allows everything.
        STD_INSIST(opts->uriSchemes.length() == 5);
        STD_INSIST(opts->uriSchemeAllowed(StringView(u8"http")));
        STD_INSIST(opts->uriSchemeAllowed(StringView(u8"https")));
        STD_INSIST(opts->uriSchemeAllowed(StringView(u8"file")));
        STD_INSIST(opts->uriSchemeAllowed(StringView(u8"mailto")));
        STD_INSIST(opts->uriSchemeAllowed(StringView(u8"gemini")));
        STD_INSIST(!opts->uriSchemeAllowed(StringView(u8"nosuch")));
    }

    STD_TEST(TheDividerDefaultsToOnePixelOfItsOwnGreen) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char* argv[] = {program, config, emptyConfig, nullptr};

        Options* const opts = Options::create(*pool, *Brand::generic(), argv, 3);

        // One pixel: the smallest thing that is still a line. Zero was
        // the old A10 default and is what left nothing to see.
        STD_INSIST(opts->paneDividerWidth == 1);
        // T8: constant, not derived. The premise first - the seam's
        // colour and the palette entry it used to be taken from have to
        // differ at all, or "it is not the palette's" would
        // pass on a tree where the option had quietly gone back to
        // deriving itself and the scheme happened to be green.
        const bool differsFromBrightBlack = opts->paneDividerColor.red != opts->vt.palette[8].red || opts->paneDividerColor.green != opts->vt.palette[8].green || opts->paneDividerColor.blue != opts->vt.palette[8].blue;
        STD_INSIST(differsFromBrightBlack);
        STD_INSIST(opts->paneDividerColor.red == 0x00);
        STD_INSIST(opts->paneDividerColor.green == 0xcd);
        STD_INSIST(opts->paneDividerColor.blue == 0x00);
        // And it is not simply the background, which is the answer a
        // seam that stayed invisible would give.
        const bool sameAsBackground = opts->paneDividerColor.red == opts->vt.bg.red && opts->paneDividerColor.green == opts->vt.bg.green && opts->paneDividerColor.blue == opts->vt.bg.blue;
        STD_INSIST(!sameAsBackground);
    }

    STD_TEST(TheCommandLineSetsTheDividerWidthAndColour) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char widthFlag[] = "-paneDividerWidth";
        char width[] = "6";
        char colourFlag[] = "-paneDividerColor";
        char colour[] = "#ff0000";
        char* argv[] = {program, config, emptyConfig, widthFlag, width, colourFlag, colour, nullptr};

        Options* const opts = Options::create(*pool, *Brand::generic(), argv, 7);

        STD_INSIST(opts->paneDividerWidth == 6);
        STD_INSIST(opts->paneDividerColor.red == 255);
        STD_INSIST(opts->paneDividerColor.green == 0);
        STD_INSIST(opts->paneDividerColor.blue == 0);
        // The given colour beat the scheme's, which is the whole point of
        // the option and the half a default-only test cannot see.
        STD_INSIST(opts->paneDividerColor.red != opts->vt.palette[8].red || opts->paneDividerColor.green != opts->vt.palette[8].green || opts->paneDividerColor.blue != opts->vt.palette[8].blue);
    }

    // T10, retargeted by T8. The pair used to promise that an untouched
    // config drew the solid window upstream draws; it now promises the
    // translucent one this fork ships. Both halves are asserted, because
    // either alone is satisfiable by an accident: an opacity below 100
    // with no backdrop shows the desktop raw, and a backdrop at 100 is
    // the case the startup warning exists for.
    STD_TEST(TranslucencyDefaultsToGlassOverASixtyPercentBackground) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char* argv[] = {program, config, emptyConfig, nullptr};

        Options* const opts = Options::create(*pool, *Brand::generic(), argv, 3);

        STD_INSIST(opts->backgroundOpacity == 60);
        STD_INSIST(opts->backgroundBlur == BackdropMode::Glass);
    }

    STD_TEST(TranslucencyComesFromTheConfigAndTheCommandLine) {
        auto pool = ObjPool::fromMemory();
        StringBuilder path;
        writeTempConfig(path, StringView(u8"backgroundOpacity = 40\nbackgroundBlur = true\n"));

        {
            char program[] = "st";
            char configFlag[] = "-config";
            char* argv[] = {program, configFlag, path.cStr(), nullptr};

            Options* const opts = Options::create(*pool, *Brand::generic(), argv, 3);

            STD_INSIST(opts->backgroundOpacity == 40);
            STD_INSIST(opts->backgroundBlur == BackdropMode::Blur);
        }

        {
            // The command line beats the file, and '-backgroundBlur
            // off' is an explicit Off that has to beat a configured
            // true. It is also the replacement for '+backgroundBlur',
            // which SepArg refuses outright now that the option carries
            // a value.
            char program[] = "st";
            char configFlag[] = "-config";
            char opacityFlag[] = "-backgroundOpacity";
            char opacity[] = "75";
            char blurFlag[] = "-backgroundBlur";
            char blurValue[] = "off";
            char* argv[] = {program, configFlag, path.cStr(), opacityFlag, opacity, blurFlag, blurValue, nullptr};

            Options* const opts = Options::create(*pool, *Brand::generic(), argv, 7);

            STD_INSIST(opts->backgroundOpacity == 75);
            STD_INSIST(opts->backgroundBlur == BackdropMode::Off);
        }

        ::unlink(path.cStr());
    }

    // R1-test. Three places went into wave 1 with no observer at all,
    // and T1 named them itself. Two are reachable without a process and
    // live here: the round trip between the spellings the parser
    // accepts and the name the dump prints, and the form hint both
    // SepArg refusals grew. The third - the "(default: off)" tail
    // printUsage() started printing when the option changed kind -
    // needs the help text and lives in tst/test_options.py.
    STD_TEST(EveryBackdropSpellingParsesAndTheNamesPrintBackUnchanged) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char modeFlag[] = "-backgroundBlur";

        struct Spelling {
            const char* text;
            BackdropMode mode;
        };
        const Spelling canonical[] = {
            {"off", BackdropMode::Off},
            {"blur", BackdropMode::Blur},
            {"glass", BackdropMode::Glass},
        };

        // The premise, stated before anything is read back. A parser
        // that answered Off to every value, or a backdropModeName()
        // collapsed onto one string, would satisfy a round trip that
        // never checked the three ends were distinct to begin with -
        // and this is exactly the shape that has passed on nothing
        // eight times in this repository.
        for (size_t outer = 0; outer < 3; ++outer) {
            for (size_t inner = outer + 1; inner < 3; ++inner) {
                STD_INSIST(StringView(canonical[outer].text) != StringView(canonical[inner].text));
                STD_INSIST(canonical[outer].mode != canonical[inner].mode);
                STD_INSIST(backdropModeName(canonical[outer].mode) != backdropModeName(canonical[inner].mode));
            }
        }

        for (const Spelling& probe : canonical) {
            char value[16];
            ::strcpy(value, probe.text);
            char* argv[] = {program, config, emptyConfig, modeFlag, value, nullptr};

            Options* const opts = Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);

            STD_INSIST(opts->backgroundBlur == probe.mode);
            // One table for both directions. The dump prints this name,
            // the config comment offers it to the user as something to
            // type, and -help offers one of them as an example: a name
            // the parser would refuse is a lie in three places at once.
            STD_INSIST(backdropModeName(opts->backgroundBlur) == StringView(probe.text));
        }

        // The compatibility half, and the whole reason the option could
        // change kind at all: a config written while this was a flag
        // still means what it meant.
        const Spelling aliases[] = {
            {"false", BackdropMode::Off},
            {"true", BackdropMode::Blur},
        };
        for (const Spelling& probe : aliases) {
            char value[16];
            ::strcpy(value, probe.text);
            char* argv[] = {program, config, emptyConfig, modeFlag, value, nullptr};

            Options* const opts = Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);

            STD_INSIST(opts->backgroundBlur == probe.mode);
        }

        // And from a file, quoted, which is how both example configs
        // spell it now. A bare true is a TOML boolean and a quoted
        // "glass" is a TOML string; only the second shape carries the
        // mode this option was widened for.
        {
            StringBuilder path;
            writeTempConfig(path, StringView(u8"backgroundBlur = \"glass\"\n"));
            char configFlag[] = "-config";
            char* argv[] = {program, configFlag, path.cStr(), nullptr};

            Options* const opts = Options::create(*pool, *Brand::generic(), argv, 3);

            STD_INSIST(opts->backgroundBlur == BackdropMode::Glass);
            ::unlink(path.cStr());
        }
    }

    STD_TEST(AnUnknownBackdropModeIsRejectedAndTheThreeNamesAreOffered) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char modeFlag[] = "-backgroundBlur";

        // 'on' and '1' are what a hand reaching for the old flag types;
        // the empty string is what an unquoted config key can deliver.
        // None of them may be guessed at - a mode silently read as Off
        // is the quiet substitution the loud refusal exists to prevent.
        const char* const rejected[] = {"on", "1", "yes", "blurred", ""};
        for (const char* value : rejected) {
            char text[16];
            ::strcpy(text, value);
            char* argv[] = {program, config, emptyConfig, modeFlag, text, nullptr};
            bool threw = false;
            try {
                Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);
            } catch (Exception& error) {
                threw = true;
                const StringView message = error.description();
                STD_INSIST(message.search(StringView(u8"-backgroundBlur")) != nullptr);
                // The refusal has to name the way out, not merely say
                // no: all three legal spellings, in the message itself.
                STD_INSIST(message.search(backdropModeName(BackdropMode::Off)) != nullptr);
                STD_INSIST(message.search(backdropModeName(BackdropMode::Blur)) != nullptr);
                STD_INSIST(message.search(backdropModeName(BackdropMode::Glass)) != nullptr);
            }
            STD_INSIST(threw);
        }
        // The control is the test above: the three canonical spellings
        // and the two aliases are accepted there, so this one cannot be
        // satisfied by a parser that rejects everything.
    }

    STD_TEST(TheBackdropOptionSpelledAsAFlagIsToldWhatShapeToUse) {
        // Unobserved before this test, and named as such by T1. The
        // option takes a value now, so every finger and every config
        // that still spells it as a flag lands in one of these two
        // refusals; both carry a tail naming the shape. The only
        // assertions that existed - tst/test_options.py's 'missing
        // value' and "'+' is invalid here" - are on the base complaint
        // and survive dropping the tail whole.
        //
        // F1b turned that tail from one example into the whole set.
        // The example was the option's hard default, and this option's
        // hard default is 'off' - the single value that answers "how do
        // I switch this on?" with "you don't". The set is neutral
        // between the two refusals, '+backgroundBlur' having genuinely
        // meant off, and it is the same set the parser recites when it
        // refuses a name outside it: the last block below is what holds
        // the two messages to one story.
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char modeFlag[] = "-backgroundBlur";

        // The premise, before any of it is leaned on: three searches for
        // three names prove nothing while the three names might be one
        // string. R1-test's M6 - Glass printing back as "blur" - is that
        // collapse exactly, and it must fail here rather than pass.
        const StringView names[] = {
            backdropModeName(BackdropMode::Off),
            backdropModeName(BackdropMode::Blur),
            backdropModeName(BackdropMode::Glass),
        };
        STD_INSIST(names[0] != names[1]);
        STD_INSIST(names[1] != names[2]);
        STD_INSIST(names[0] != names[2]);

        // The set as the hint spells it, carried out of the first
        // refusal by copy - the Exception owning the message is gone by
        // the time the second one is read.
        char offered[64];
        size_t offeredLength = 0;

        struct Refusal {
            const char* argument;
            const char* complaint;
        };
        const Refusal refusals[] = {
            {"-backgroundBlur", ": missing value"},
            {"+backgroundBlur", ": '+' is invalid here"},
        };
        for (const Refusal& probe : refusals) {
            char argument[32];
            ::strcpy(argument, probe.argument);
            char* argv[] = {program, config, emptyConfig, argument, nullptr};
            bool threw = false;
            try {
                Options::create(*pool, *Brand::generic(), argv, 4, OptionsLoad::Reload);
            } catch (Exception& error) {
                threw = true;
                const StringView message = error.description();
                // The half that already had an observer.
                STD_INSIST(message.search(StringView(probe.complaint)) != nullptr);
                const StringView lead(u8"; -backgroundBlur takes a value: ");
                const u8* const at = message.search(lead);
                STD_INSIST(at != nullptr);

                const StringView set(at + lead.length(), message.end());
                STD_INSIST(!set.empty());

                // Every mode is named. Naming only the default is the
                // shape this test exists to keep out: a reader who wants
                // the backdrop on must not be handed 'off' alone.
                for (const StringView& name : names) {
                    STD_INSIST(set.search(name) != nullptr);
                }

                // And what is named is what the parser takes. Read back
                // out of the message, fed in, printed back - so the
                // offer cannot rot into advice that fails.
                for (const StringView& name : names) {
                    char value[16];
                    STD_INSIST(name.length() < sizeof(value));
                    ::memcpy(value, name.data(), name.length());
                    value[name.length()] = '\0';
                    char* accepted[] = {program, config, emptyConfig, modeFlag, value, nullptr};

                    Options* const opts = Options::create(*pool, *Brand::generic(), accepted, 5, OptionsLoad::Reload);

                    STD_INSIST(backdropModeName(opts->backgroundBlur) == name);
                }

                // Both refusals offer one and the same set.
                if (offeredLength == 0) {
                    STD_INSIST(set.length() < sizeof(offered));
                    ::memcpy(offered, set.data(), set.length());
                    offered[set.length()] = '\0';
                    offeredLength = set.length();
                } else {
                    STD_INSIST(set == StringView(offered));
                }
            }
            STD_INSIST(threw);
        }
        STD_INSIST(offeredLength != 0);

        // The third message a hand reaching for the old flag can raise,
        // and the one the other two must not contradict: the parser's
        // own refusal of a name outside the set has to recite that same
        // set, word for word. Two texts drifting apart is how a user
        // ends up told two different things about one option.
        {
            char unknown[] = "sparkle";
            char* argv[] = {program, config, emptyConfig, modeFlag, unknown, nullptr};
            bool threw = false;
            try {
                Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);
            } catch (Exception& error) {
                threw = true;
                STD_INSIST(error.description().search(StringView(offered)) != nullptr);
            }
            STD_INSIST(threw);
        }
    }

    // Both ends of the range and a non-number. 101 is the interesting
    // one: 0..100 is a percentage, and a ceiling of 65535 would let a
    // u16 through that the shader packs into seven bits.
    STD_TEST(AnOpacityOutsideTheRangeIsRejected) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char opacityFlag[] = "-backgroundOpacity";

        const char* const rejected[] = {"101", "-1", "half"};
        for (const char* value : rejected) {
            char opacity[16];
            ::strcpy(opacity, value);
            char* argv[] = {program, config, emptyConfig, opacityFlag, opacity, nullptr};
            bool threw = false;
            try {
                Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);
            } catch (Exception& error) {
                threw = true;
                STD_INSIST(error.description().search(StringView(u8"-backgroundOpacity")) != nullptr);
            }
            STD_INSIST(threw);
        }

        // And the ends themselves are accepted, or the test above would
        // pass just as well against an option that rejects everything.
        const char* const accepted[] = {"0", "100"};
        for (const char* value : accepted) {
            char opacity[16];
            ::strcpy(opacity, value);
            char* argv[] = {program, config, emptyConfig, opacityFlag, opacity, nullptr};
            Options* const opts = Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);
            STD_INSIST(opts->backgroundOpacity == (value[0] == '0' ? 0 : 100));
        }
    }

    // C10. The absence is the interesting half: an unset sidebarColor
    // is not a colour, it is "keep deriving the panel from bg and fg",
    // and that is what keeps a fork whose upstream has no such option
    // drawing what it always drew.
    STD_TEST(TheSidebarColourIsUnsetUntilSomebodySetsIt) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char* argv[] = {program, config, emptyConfig, nullptr};

        Options* const opts = Options::create(*pool, *Brand::generic(), argv, 3);

        STD_INSIST(!opts->sidebarColorSet);
    }

    STD_TEST(TheSidebarColourComesFromTheConfigAndTheCommandLine) {
        auto pool = ObjPool::fromMemory();
        StringBuilder path;
        writeTempConfig(path, StringView(u8"sidebarColor = \"#204060\"\n"));

        {
            char program[] = "st";
            char configFlag[] = "-config";
            char* argv[] = {program, configFlag, path.cStr(), nullptr};

            Options* const opts = Options::create(*pool, *Brand::generic(), argv, 3);

            STD_INSIST(opts->sidebarColorSet);
            STD_INSIST(opts->sidebarColor.red == 0x20);
            STD_INSIST(opts->sidebarColor.green == 0x40);
            STD_INSIST(opts->sidebarColor.blue == 0x60);
        }

        {
            // The command line beats the file. Without this half, a
            // parser that read the config and ignored argv would pass.
            char program[] = "st";
            char configFlag[] = "-config";
            char colourFlag[] = "-sidebarColor";
            char colour[] = "#0a0b0c";
            char* argv[] = {program, configFlag, path.cStr(), colourFlag, colour, nullptr};

            Options* const opts = Options::create(*pool, *Brand::generic(), argv, 5);

            STD_INSIST(opts->sidebarColorSet);
            STD_INSIST(opts->sidebarColor.red == 0x0a);
            STD_INSIST(opts->sidebarColor.green == 0x0b);
            STD_INSIST(opts->sidebarColor.blue == 0x0c);
        }

        ::unlink(path.cStr());
    }

    STD_TEST(AGarbageSidebarColourIsRejected) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char colourFlag[] = "-sidebarColor";
        char colour[] = "not-a-colour";
        char* argv[] = {program, config, emptyConfig, colourFlag, colour, nullptr};

        bool threw = false;
        try {
            Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);
        } catch (Exception& error) {
            threw = true;
            // Named, so the user is told which option was wrong.
            STD_INSIST(error.description().search(StringView(u8"sidebarColor")) != nullptr);
        }
        STD_INSIST(threw);
    }

    STD_TEST(AGarbageDividerWidthIsRejected) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char widthFlag[] = "-paneDividerWidth";
        char width[] = "wide";
        char* argv[] = {program, config, emptyConfig, widthFlag, width, nullptr};

        bool threw = false;
        try {
            // Reload, for the reason the hotkey test above gives: on this
            // error Startup calls exit() and takes the test binary with
            // it.
            Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);
        } catch (Exception& error) {
            threw = true;
            STD_INSIST(error.description().search(StringView(u8"-paneDividerWidth")) != nullptr);
        }
        STD_INSIST(threw);
    }

    // R9-qa. The width test above rejects a non-number; these are the
    // two neighbours it does not reach - a number past the ceiling, and
    // a colour that is not one. Both go through different code (the
    // range check, and convColor) and neither was asserted.
    STD_TEST(ADividerWidthPastTheCeilingAndAGarbageColourAreBothRejected) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";

        {
            char widthFlag[] = "-paneDividerWidth";
            char width[] = "5000";
            char* argv[] = {program, config, emptyConfig, widthFlag, width, nullptr};
            bool threw = false;
            try {
                Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);
            } catch (Exception& error) {
                threw = true;
                STD_INSIST(error.description().search(StringView(u8"-paneDividerWidth")) != nullptr);
            }
            STD_INSIST(threw);
        }

        {
            char colourFlag[] = "-paneDividerColor";
            char colour[] = "not-a-colour";
            char* argv[] = {program, config, emptyConfig, colourFlag, colour, nullptr};
            bool threw = false;
            try {
                Options::create(*pool, *Brand::generic(), argv, 5, OptionsLoad::Reload);
            } catch (Exception& error) {
                threw = true;
                // Named, so the user is told which option was wrong and
                // not merely that something was.
                STD_INSIST(error.description().search(StringView(u8"paneDividerColor")) != nullptr);
            }
            STD_INSIST(threw);
        }
    }

    STD_TEST(DesktopLaunchTurnsTheLoginHardDefaultOn) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char* argv[] = {program, config, emptyConfig, nullptr};

        Options* const options = Options::create(*pool, *Brand::generic(), argv, 3, OptionsLoad::Startup, true);

        STD_INSIST(options->login);
    }

    STD_TEST(DesktopLaunchHonoursExplicitLoginFalseFromCliAndConfig) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char disableLogin[] = "+login";
        char* cliArgv[] = {program, config, emptyConfig, disableLogin, nullptr};

        Options* const cli = Options::create(*pool, *Brand::generic(), cliArgv, 4, OptionsLoad::Startup, true);
        STD_INSIST(!cli->login);

        Buffer path = writeTempConfig(StringView(u8"login = false\n"));
        char* configArgv[] = {program, config, path.cStr(), nullptr};
        Options* const configured = Options::create(*pool, *Brand::generic(), configArgv, 3, OptionsLoad::Startup, true);
        STD_INSIST(!configured->login);
        ::unlink(path.cStr());
    }

    STD_TEST(OrdinaryLaunchKeepsTheLoginDefaultAndHonoursExplicitTrue) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char* defaultArgv[] = {program, config, emptyConfig, nullptr};
        char enableLogin[] = "-login";
        char* explicitArgv[] = {program, config, emptyConfig, enableLogin, nullptr};

        Options* const defaults = Options::create(*pool, *Brand::generic(), defaultArgv, 3, OptionsLoad::Startup, false);
        Options* const explicitTrue = Options::create(*pool, *Brand::generic(), explicitArgv, 4, OptionsLoad::Startup, false);

        STD_INSIST(!defaults->login);
        STD_INSIST(explicitTrue->login);
    }

    STD_TEST(ConfigReloadReusesTheCapturedDesktopLaunchClassification) {
        auto pool = ObjPool::fromMemory();
        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        // Options::create compacts its argv, so each parse gets an array
        // of its own just as ConfigImpl rebuilds one for every reload.
        char* startupArgv[] = {program, config, emptyConfig, nullptr};
        char* reloadArgv[] = {program, config, emptyConfig, nullptr};
        char* ordinaryArgv[] = {program, config, emptyConfig, nullptr};

        Options* const startup = Options::create(*pool, *Brand::generic(), startupArgv, 3, OptionsLoad::Startup, true);
        Options* const reload = Options::create(*pool, *Brand::generic(), reloadArgv, 3, OptionsLoad::Reload, true);
        Options* const ordinary = Options::create(*pool, *Brand::generic(), ordinaryArgv, 3, OptionsLoad::Reload, false);

        // The control keeps true/false and desktop/ordinary distinct.
        STD_INSIST(!ordinary->login);
        STD_INSIST(startup->login);
        STD_INSIST(reload->login);
    }

    // F6, R6-sec V1. Options::uriSchemeAllowed() answers "no" on an
    // instance whose trie was never built, instead of dereferencing the
    // null it used to. The branch is real and reachable - Composer's
    // constructor puts exactly such an Options in its slot before any
    // configuration is read (composer.cpp) - and an fprintf placed in
    // it did not fire once across all 963 tests. Nothing executed it,
    // so returning true from it, or going back to the dereference,
    // would both have passed green.
    //
    // What is guarded is a policy about the world outside this process:
    // which schemes a link may be opened with. An instance that has not
    // been told the policy has to refuse, not permit.
    STD_TEST(AnOptionsNobodyParsedPermitsNoUriSchemeAndAParsedOnePermitsHttp) {
        auto pool = ObjPool::fromMemory();

        // Built the way Composer builds its placeholder: make<Options>()
        // and no create(), which is the only way to hold one of these.
        Options* const unparsed = pool->make<Options>();
        STD_INSIST(unparsed->uriSchemeTrie == nullptr);

        // http, and not some scheme nobody allows: a parsed Options
        // permits it, which is what makes the answer below a statement
        // about *this* instance rather than about the scheme. The
        // assertion pair at the end is the fixture's own proof - without
        // the parsed half, "false" here would hold just as well for a
        // uriSchemeAllowed() that had been rewritten to refuse
        // everything, and this test would be guarding nothing.
        STD_INSIST(!unparsed->uriSchemeAllowed(StringView(u8"http")));
        STD_INSIST(!unparsed->uriSchemeAllowed(StringView(u8"https")));
        STD_INSIST(!unparsed->uriSchemeAllowed(StringView(u8"file")));
        // Case folding is on the far side of the null check, so this is
        // the same branch and not a second one - asserted so a fix that
        // moved the check below the fold is caught here rather than by a
        // crash somewhere else.
        STD_INSIST(!unparsed->uriSchemeAllowed(StringView(u8"HTTP")));
        // And the empty scheme, which is what a malformed URI offers.
        STD_INSIST(!unparsed->uriSchemeAllowed(StringView(u8"")));

        char program[] = "st";
        char config[] = "-config";
        char emptyConfig[] = "/dev/null";
        char* argv[] = {program, config, emptyConfig, nullptr};
        Options* const parsed = Options::create(*pool, *Brand::generic(), argv, 3);

        STD_INSIST(parsed->uriSchemeTrie != nullptr);
        STD_INSIST(parsed->uriSchemeAllowed(StringView(u8"http")));
        STD_INSIST(parsed->uriSchemeAllowed(StringView(u8"HTTP")));
        STD_INSIST(!parsed->uriSchemeAllowed(StringView(u8"nosuch")));
    }
}
