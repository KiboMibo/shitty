/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#if defined(__APPLE__)

#include "brand.h"
#include "composer.h"
#include "configuration.h"
#include "options.h"
#include "settings_store.h"
#include "toml.h"

#include <lib/vterm/fatal.h>
#include <lib/vterm/listener.h>

#include <std/alg/defer.h>
#include <std/ios/fs_utils.h>
#include <std/sys/fd.h>
#include <std/tst/args.h>
#include <std/tst/ut.h>

#include <crt_externs.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <mach-o/dyld.h>
#include <removefile.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/file.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

using namespace stl;

namespace {
    using enum SettingsStatus;

    // The runner can have other threads. Re-exec just this test before
    // changing the environment or arming a timeout for blocking I/O.
    bool inChild(ExecContext& ctx, StringView name) {
        if (ctx.args().find(u8"settings-child")) {
            alarm(10);
            return true;
        }
        char binary[PATH_MAX];
        uint32_t size = sizeof(binary);
        STD_INSIST(_NSGetExecutablePath(binary, &size) == 0);
        StringBuilder filter;
        filter << StringView(u8"SettingsStore::") << name;
        char child[] = "--settings-child", threads[] = "--threads=1";
        char* argv[] = {binary, filter.cStr(), child, threads, nullptr};
        pid_t pid;
        STD_INSIST(posix_spawn(&pid, binary, nullptr, nullptr, argv, *_NSGetEnviron()) == 0);
        int status;
        pid_t result;
        do {
            result = waitpid(pid, &status, 0);
        } while (result < 0 && errno == EINTR);
        STD_INSIST(result == pid && WIFEXITED(status) && WEXITSTATUS(status) == 0);
        return false;
    }

    void put(Buffer& path, StringView text) {
        ScopedFD fd(open(path.cStr(), O_WRONLY | O_CREAT | O_TRUNC, 0600));
        STD_INSIST(fd.get() >= 0);
        STD_INSIST(text.empty() || fd.write(text.data(), text.length()) == text.length());
    }

    // Independent of readSettingsFile, including for an old draft whose
    // path has since been replaced by another file, a link or a FIFO.
    struct OnDisk {
        struct stat metadata{};
        Buffer bytes;

        explicit OnDisk(Buffer& path) {
            if (lstat(path.cStr(), &metadata) != 0) {
                STD_INSIST(errno == ENOENT);
            } else if (S_ISREG(metadata.st_mode)) {
                readFileContent(path, bytes);
            }
        }
    };

    struct ConfigListener final: Listener {
        Composer& composer;
        size_t calls = 0;
        const Options* observed = nullptr;

        explicit ConfigListener(Composer& c) : composer(c) {
            c.configChangedListeners.pushBack(this);
        }

        void onListen(void*) override {
            ++calls;
            observed = composer.opts;
        }
    };

    struct Store {
        ObjPool::Ref pool = ObjPool::fromMemory();
        Composer& composer = *pool->make<Composer>(pool.mutPtr(), *Brand::generic());
        ConfigListener listener{composer};
        Vector<SettingInfo> fields;
        StringBuilder dir, path, base, error;
        Buffer bytes;
        bool existed = false;

        Store() {
            const char* tmp = getenv("TMPDIR");
            dir << StringView(tmp && *tmp ? tmp : "/tmp") << StringView(u8"/settings_ut.XXXXXX");
            STD_INSIST(mkdtemp(dir.cStr()) != nullptr);
            path << StringView(dir) << StringView(u8"/terminal.toml");
            base << StringView(dir) << StringView(u8"/base.toml");
            collectSettings(fields);
            composer.config = Config::create(composer);
        }

        ~Store() {
            removefile(dir.cStr(), nullptr, REMOVEFILE_RECURSIVE);
        }

        void read() {
            error.reset();
            STD_INSIST(readSettingsFile(path, bytes, existed, error));
        }

        template <typename... Args>
        void start(StringView text, Args... args) {
            put(path, text);
            char program[] = "terminal", config[] = "-config";
            char* argv[] = {program, config, path.cStr(), args..., nullptr};
            int count = 3 + sizeof...(args);
            composer.config->initialize(&count, argv);
            read();
            STD_INSIST(existed && StringView(bytes) == text && listener.calls == 0);
        }

        SettingInfo field(StringView key) const {
            for (const auto& info : fields) {
                if (info.key == key) {
                    return info;
                }
            }
            raiseError(StringView(u8"Missing setting: "), key);
        }

        void checkFiles() {
            DIR* entries = opendir(dir.cStr());
            STD_INSIST(entries != nullptr);
            STD_DEFER { closedir(entries); };
            while (const auto* entry = readdir(entries)) {
                StringView name(entry->d_name);
                STD_INSIST(name == u8"." || name == u8".." || name == u8"terminal.toml" || name == u8"base.toml");
            }
        }

        void change(StringView key, const char* value, SettingsStatus expected = Saved) {
            const auto* original = composer.opts;
            const size_t calls = listener.calls;
            const OnDisk before(path);
            const StringView input(value ? value : "");
            error.reset();
            const auto status = saveSetting(composer, field(key), value ? &input : nullptr, bytes, existed, error);
            if (status != expected) {
                raiseError(key, StringView(u8": expected status "), (int)expected, StringView(u8", got "), (int)status,
                           StringView(u8" "), StringView(error));
            }
            if (status == Saved) {
                STD_INSIST(composer.opts != original && listener.observed == composer.opts && listener.calls == calls + 1);
            } else {
                STD_INSIST(composer.opts == original && listener.calls == calls);
                STD_INSIST(status == Unchanged || !error.empty());
            }
            OnDisk after(path);
            if (status == Saved || status == ReloadFailed) {
                STD_INSIST(S_ISREG(after.metadata.st_mode) && after.metadata.st_ino != before.metadata.st_ino);
                bytes.xchg(after.bytes);
                existed = true;
            } else {
                STD_INSIST(after.metadata.st_ino == before.metadata.st_ino && after.metadata.st_mode == before.metadata.st_mode);
                STD_INSIST(StringView(after.bytes) == StringView(before.bytes));
            }
        }
    };
}

STD_TEST_SUITE(SettingsStore) {
    STD_TEST(OneEditSurvivesRestartAndRepeatsDoNotPublishOrReplace) {
        Store s;
        s.start(u8"# keep\nfontsize = 17 # points\n");
        STD_INSIST(s.composer.opts->fontsize == 17);
        s.change(u8"fontsize", " 22\t");
        STD_INSIST(StringView(s.bytes) == u8"# keep\nfontsize = 22 # points\n");
        STD_INSIST(s.composer.opts->fontsize == 22 && s.listener.calls == 1);
        STD_INSIST((OnDisk(s.path).metadata.st_mode & 0777) == 0600);
        s.change(u8"fontsize", "22", Unchanged);
        s.change(u8"border", nullptr, Unchanged);
        STD_INSIST(s.listener.calls == 1);

        Composer& fresh = *s.pool->make<Composer>(s.pool.mutPtr(), *Brand::generic());
        fresh.config = Config::create(fresh);
        char program[] = "terminal", config[] = "-config";
        char* argv[] = {program, config, s.path.cStr(), nullptr};
        int count = 3;
        fresh.config->initialize(&count, argv);
        STD_INSIST(fresh.opts->fontsize == 22);
        STD_INSIST(chmod(s.path.cStr(), 0640) == 0);
        s.change(u8"fontsize", "23");
        STD_INSIST((OnDisk(s.path).metadata.st_mode & 0777) == 0640);
        s.checkFiles();
    }

    STD_TEST(OnlyFirstWriteCreatesTheDefaultDirectoryAndPrivateFile) {
        if (!inChild(_ctx, name())) {
            return;
        }
        Store s;
        STD_INSIST(setenv("XDG_CONFIG_HOME", s.dir.cStr(), 1) == 0);
        char program[] = "terminal";
        char* argv[] = {program, nullptr};
        int count = 1;
        s.composer.config->initialize(&count, argv);
        s.path.reset();
        s.path << StringView(s.dir) << StringView(u8"/terminal/terminal.toml");
        STD_INSIST(s.composer.opts->configPath == StringView(s.path));
        s.read();
        STD_INSIST(!s.existed && s.bytes.empty() && !s.composer.opts->configFilePresent);
        s.change(u8"border", nullptr, Unchanged);
        s.checkFiles();
        s.change(u8"border", "8");
        STD_INSIST(s.composer.opts->border == 8 && StringView(s.bytes) == u8"border = 8\n");
        STD_INSIST((OnDisk(s.path).metadata.st_mode & 0777) == 0600);

        // A real reload resolves the default path again. Redirect only that
        // lookup to broken TOML after the original snapshot was published.
        Store other;
        StringBuilder alternate;
        alternate << StringView(other.dir) << StringView(u8"/terminal");
        STD_INSIST(mkdir(alternate.cStr(), 0700) == 0);
        alternate << StringView(u8"/terminal.toml");
        put(alternate, u8"border = ???");
        STD_INSIST(setenv("XDG_CONFIG_HOME", other.dir.cStr(), 1) == 0);
        s.change(u8"border", "9", ReloadFailed);
        STD_INSIST(StringView(s.error).search(u8"Saved to disk. Reload failed"));
        STD_INSIST(s.composer.opts->border == 8 && StringView(s.bytes) == u8"border = 9\n");
        STD_INSIST(setenv("XDG_CONFIG_HOME", s.dir.cStr(), 1) == 0);
        s.composer.config->reload();
        STD_INSIST(s.composer.opts->border == 9 && s.listener.calls == 2);
    }

    STD_TEST(ResetRevealsRelativeImportsAndDesktopLogin) {
        Store s;
        s.composer.desktopLaunch = true;
        const StringView main = u8"import = [\"base.toml\"]\n";
        const StringView imported = u8"border = 9\nfont = ['Base', 'Fallback']\n";
        put(s.base, imported);
        s.start(main);
        STD_INSIST(s.composer.opts->border == 9 && s.composer.opts->login);
        s.change(u8"border", "2");
        STD_INSIST(s.composer.opts->border == 2);
        s.change(u8"border", nullptr);
        STD_INSIST(s.composer.opts->border == 9 && StringView(s.bytes) == main);
        s.change(u8"font", "Local\r\n\nSecond\r\n");
        STD_INSIST(s.composer.opts->fontnames.length() == 2 && s.composer.opts->fontnames[0] == u8"Local" && s.composer.opts->fontnames[1] == u8"Second");
        s.change(u8"font", nullptr);
        STD_INSIST(s.composer.opts->fontnames.length() == 2 && s.composer.opts->fontnames[0] == u8"Base" && s.composer.opts->fontnames[1] == u8"Fallback");
        STD_INSIST(StringView(s.bytes) == main);
        s.change(u8"login", "false");
        STD_INSIST(!s.composer.opts->login && StringView(s.bytes).endsWith(u8"login = false\n"));
        s.change(u8"login", nullptr);
        STD_INSIST(s.composer.opts->login && StringView(s.bytes) == main && StringView(OnDisk(s.base).bytes) == imported);
    }

    STD_TEST(NeitherResetNorEditCanExposeAnInvalidOrMissingImport) {
        Store s;
        put(s.base, u8"border = 3001\n");
        s.start(u8"import = ['base.toml']\nborder = 4\n");
        s.change(u8"border", nullptr, Invalid);
        STD_INSIST(unlink(s.base.cStr()) == 0);
        s.change(u8"border", "7", Invalid);
        STD_INSIST(s.composer.opts->border == 4);
        s.checkFiles();
        put(s.base, u8"border = 9\n");
        s.change(u8"border", nullptr);
        STD_INSIST(s.composer.opts->border == 9);
    }

    STD_TEST(SplicesOnlyTheQuotedRootValueInOriginalBytes) {
        Store s;
        const StringView prefix = u8"\ufefftitle = '''# notes\r\nfontsize = 64\r\n'''\r\n# bg = 'abc'\r\n"
                                  u8"directory = '${HOME}/repo'\r\nunknown = { fontsize = 3 }\r\n";
        const StringView suffix = u8"\t# after\r\n  [other.nested]\r\nfontsize = 55\r\n[[symbolFont]]\r\nfont = 'Symbols'";
        StringBuilder source, expected;
        source << prefix << StringView(u8"  \"font\\u0073ize\" =\t17") << suffix;
        s.start(source);
        s.change(u8"fontsize", "22");
        expected << prefix << StringView(u8"  \"font\\u0073ize\" =\t22") << suffix;
        STD_INSIST(StringView(s.bytes) == StringView(expected) && s.composer.opts->fontsize == 22);
        s.change(u8"bg", "#123456");
        expected.reset();
        expected << prefix << StringView(u8"  \"font\\u0073ize\" =\t22\t# after\r\nbg = \"#123456\"\r\n"
                                         u8"  [other.nested]\r\nfontsize = 55\r\n[[symbolFont]]\r\nfont = 'Symbols'");
        STD_INSIST(StringView(s.bytes) == StringView(expected) && s.composer.opts->vt.bg.red == 0x12);
    }

    STD_TEST(InsertsBeforeArrayTablesAndResetsOnlyTheRootList) {
        Store s;
        s.start(u8"# fonts\n  [[symbolFont]]\nfont = 'Symbols'");
        s.change(u8"font", "Sans");
        STD_INSIST(StringView(s.bytes) == u8"# fonts\nfont = [\"Sans\"]\n  [[symbolFont]]\nfont = 'Symbols'");
        STD_INSIST(s.composer.opts->fontnames[0] == u8"Sans" && !s.composer.opts->symbolFonts.empty() && s.composer.opts->symbolFonts[0].font == u8"Symbols");
        s.change(u8"font", nullptr);
        STD_INSIST(StringView(s.bytes) == u8"# fonts\n  [[symbolFont]]\nfont = 'Symbols'");
    }

    STD_TEST(ConfirmedListReplacementKeepsTheOuterCommentAndLineEndings) {
        Store s;
        s.start(u8"\ufeff'font' = [\r\n 'A]#', # inside\r\n 'B',\r\n] # after\r\ntitle = '# end'");
        TomlAssignment list{u8"font"};
        STD_INSIST(locateSetting(*s.pool, s.bytes, list) && list.commented);
        s.change(u8"font", "New]#");
        STD_INSIST(StringView(s.bytes) == u8"\ufeff'font' = [\"New]#\"] # after\r\ntitle = '# end'");
        s.change(u8"font", nullptr);
        STD_INSIST(StringView(s.bytes).startsWith(u8"\ufeff") && StringView(s.bytes).endsWith(u8"# after\r\ntitle = '# end'"));
        STD_INSIST(!StringView(s.bytes).search(u8"font"));
    }

    STD_TEST(LiteralTextAndListItemsRoundTripWithoutEnvironmentExpansion) {
        Store s;
        s.start(u8"# no final newline");
        const char title[] = "a \"quote\"\n\\${HOME} # ${HOME}";
        s.change(u8"title", title);
        STD_INSIST(s.composer.opts->vt.title == StringView(title));
        STD_INSIST(StringView(s.bytes).startsWith(u8"# no final newline\ntitle = \"") && StringView(s.bytes).search(u8"\\u0024{HOME}"));
        s.change(u8"font", "${HOME}\nA\\B");
        STD_INSIST(s.composer.opts->fontnames.length() == 2 && s.composer.opts->fontnames[0] == u8"${HOME}" && s.composer.opts->fontnames[1] == u8"A\\B");
        s.change(u8"title", "");
        STD_INSIST(s.composer.opts->vt.title.empty() && StringView(s.bytes).search(u8"title = \"\""));
    }

    STD_TEST(EmptyListsUseTheParsersFallbackAndMultilineItemsCannotBeSplit) {
        Store s;
        s.start(u8"font = ['Custom']\nuriScheme = ['git']\nremap = [\"one\\ntwo\"]\n");
        STD_INSIST(!settingReadOnlyReason(s.composer, s.field(u8"remap")).empty());
        s.change(u8"remap", "ctrl+b=ctrl+d", Invalid);
        s.change(u8"font", "\r\n");
        s.change(u8"uriScheme", "");
        STD_INSIST(StringView(s.bytes) == u8"font = []\nuriScheme = []\nremap = [\"one\\ntwo\"]\n");
        STD_INSIST(s.composer.opts->fontnames.length() == 1 && s.composer.opts->fontnames[0] == u8"monospace");
        STD_INSIST(s.composer.opts->uriSchemeAllowed(u8"https") && !s.composer.opts->uriSchemeAllowed(u8"git"));
    }

    STD_TEST(SnippetListReplacementsPreserveOrderAndDuplicateNames) {
        Store s;
        s.start(u8"snippet = ['same=echo first', 'same=echo middle']\n");
        STD_INSIST(s.composer.opts->snippets.length() == 2);
        STD_INSIST(s.composer.opts->snippets[0].name == s.composer.opts->snippets[1].name &&
                   s.composer.opts->snippets[0].command != s.composer.opts->snippets[1].command);

        s.change(u8"snippet", "same=echo first\nsame=echo middle\nlast=echo last");
        STD_INSIST(s.composer.opts->snippets.length() == 3);
        STD_INSIST(s.composer.opts->snippets[0].name == u8"same" && s.composer.opts->snippets[0].command == u8"echo first");
        STD_INSIST(s.composer.opts->snippets[1].name == u8"same" && s.composer.opts->snippets[1].command == u8"echo middle");
        STD_INSIST(s.composer.opts->snippets[2].name == u8"last" && s.composer.opts->snippets[2].command == u8"echo last");

        s.change(u8"snippet", "same=echo first\nsame=echo edited\nlast=echo last");
        STD_INSIST(s.composer.opts->snippets.length() == 3);
        STD_INSIST(s.composer.opts->snippets[0].name == u8"same" && s.composer.opts->snippets[0].command == u8"echo first");
        STD_INSIST(s.composer.opts->snippets[1].name == u8"same" && s.composer.opts->snippets[1].command == u8"echo edited");
        STD_INSIST(s.composer.opts->snippets[2].name == u8"last" && s.composer.opts->snippets[2].command == u8"echo last");

        s.change(u8"snippet", "same=echo first\nlast=echo last");
        STD_INSIST(s.composer.opts->snippets.length() == 2);
        STD_INSIST(s.composer.opts->snippets[0].name == u8"same" && s.composer.opts->snippets[0].command == u8"echo first");
        STD_INSIST(s.composer.opts->snippets[1].name == u8"last" && s.composer.opts->snippets[1].command == u8"echo last");
        s.change(u8"snippet", "last=echo last");
        STD_INSIST(s.composer.opts->snippets.length() == 1);
        STD_INSIST(s.composer.opts->snippets[0].name == u8"last" && s.composer.opts->snippets[0].command == u8"echo last");
        s.change(u8"snippet", "");
        STD_INSIST(s.composer.opts->snippets.empty());
        s.checkFiles();
    }

    STD_TEST(SnippetCommandsRoundTripLiterallyAcrossRestart) {
        Store s;
        s.start(u8"# snippets\n");
        const char command[] = "  printf 'привет=世界' \"$HOME\" ${HOME} C:\\tmp\\file\t  ";
        StringBuilder input;
        input << StringView(u8"unicode=") << StringView(command);
        s.change(u8"snippet", input.cStr());
        STD_INSIST(s.composer.opts->snippets.length() == 1);
        STD_INSIST(s.composer.opts->snippets[0].name == u8"unicode" && s.composer.opts->snippets[0].command == StringView(command));
        StringBuilder displayed;
        settingValue(*s.composer.opts, s.field(u8"snippet"), displayed);
        STD_INSIST(StringView(displayed) == StringView(input));
        s.change(u8"snippet", input.cStr(), Unchanged);

        Composer& fresh = *s.pool->make<Composer>(s.pool.mutPtr(), *Brand::generic());
        fresh.config = Config::create(fresh);
        char program[] = "terminal", config[] = "-config";
        char* argv[] = {program, config, s.path.cStr(), nullptr};
        int count = 3;
        fresh.config->initialize(&count, argv);
        STD_INSIST(fresh.opts->snippets.length() == 1);
        STD_INSIST(fresh.opts->snippets[0].name == u8"unicode" && fresh.opts->snippets[0].command == StringView(command));
        s.checkFiles();
    }

    STD_TEST(InvalidSnippetCommandsLeaveTheFileAndLiveListUntouched) {
        Store s;
        s.start(u8"snippet = ['keep=echo keep']\n");
        const char* invalid[] = {
            "changed=echo changed\nbad=",
            "changed=echo changed\nbad= \t ",
            "changed=echo changed\nbad=echo \x1b[31m",
            "changed=echo changed\nbad=echo\rhidden",
            "changed=echo changed\nbad=echo \x7f",
        };
        for (const char* input : invalid) {
            s.change(u8"snippet", input, Invalid);
            STD_INSIST(s.composer.opts->snippets.length() == 1);
            STD_INSIST(s.composer.opts->snippets[0].name == u8"keep" && s.composer.opts->snippets[0].command == u8"echo keep");
        }
        s.checkFiles();
    }

    STD_TEST(EveryIntegerAcceptsBothEndpointsAndRejectsBothNeighborsAndText) {
        Store s;
        s.start(u8"backgroundBlur = 'off'\n");
        const struct { StringView key; int lo, hi; } ranges[] = {
            {u8"border", 0, 3000}, {u8"paneDividerWidth", 0, 3000}, {u8"sidebarWidth", 1, 3000},
            {u8"fontsize", 1, 255}, {u8"soft", -1, 100}, {u8"backgroundOpacity", 0, 100},
            {u8"sidebarTabTint", 0, 100}, {u8"sidebarOpacity", 0, 100}, {u8"sidebarTabOpacity", 0, 100},
            {u8"panelGap", 0, 100}, {u8"panelRadius", 0, 100}, {u8"quickCornerRadius", 0, 1000},
            {u8"saveLines", 0, 50000}, {u8"unicodeWidths", 0, 99}, {u8"modifyOtherKeys", 0, 2},
        };
        for (const auto& [key, lo, hi] : ranges) {
            const int samples[] = {lo - 1, lo, hi, hi + 1};
            for (int sample : samples) {
                const bool valid = sample == lo || sample == hi;
                StringBuilder input;
                input << sample;
                s.change(key, input.cStr(), valid ? Saved : Invalid);
                if (valid) {
                    StringBuilder displayed, line;
                    settingValue(*s.composer.opts, s.field(key), displayed);
                    line << key << StringView(u8" = ") << sample << endL;
                    STD_INSIST(StringView(displayed) == StringView(input) && StringView(s.bytes).search(line));
                } else {
                    STD_INSIST(StringView(s.error).search(key));
                }
            }
            s.change(key, "1px", Invalid);
        }
        s.checkFiles();
    }

    STD_TEST(InvalidInputNeverPublishesAndACorrectionCanStillBeSaved) {
        Store s;
        s.start(u8"geometry = '84x25'\ncolor1 = '#102030'\n");
        const struct { StringView key; const char* input; } invalid[] = {
            {u8"geometry", "abc"}, {u8"colorScheme", "unknown-scheme"}, {u8"bg", "#12qq56"},
            {u8"optical", "1"}, {u8"optical", "TRUE"}, {u8"tabBar", "below"}, {u8"border", "false"},
            {u8"remap", "ctrl+=x"}, {u8"remap", "ctrl+b=ctrl+d\nctrl+=x"}, {u8"quickHotkey", ""},
            {u8"quickHotkey", "space"}, {u8"quickFullscreenHotkey", "f3"}, {u8"quickHotkey", "ctrl+missing"},
        };
        for (const auto& [key, input] : invalid) {
            s.change(key, input, Invalid);
            STD_INSIST(StringView(s.error).search(key));
        }
        s.checkFiles();
        s.change(u8"geometry", "96x42");
        STD_INSIST(s.composer.opts->nCols == 96 && s.composer.opts->nRows == 42);
        s.change(u8"remap", "ctrl+b=ctrl+d");
        STD_INSIST(s.composer.opts->remaps.length() == 1 && s.composer.opts->remaps[0] == u8"ctrl+b=ctrl+d");
        s.change(u8"quickHotkey", "cmd+shift+t");
        s.change(u8"quickFullscreenHotkey", "");
        STD_INSIST(s.composer.opts->quickHotkey == u8"cmd+shift+t" && s.composer.opts->quickFullscreenHotkey.empty());
        s.change(u8"colorScheme", "classic");
        STD_INSIST(s.composer.opts->colorSchemeName == u8"classic" && s.composer.opts->vt.palette[1].red == 0x10);
    }

    STD_TEST(OnlyPublicFieldsOfALoadedConfigCanBeSaved) {
        Store s;
        STD_INSIST(!settingReadOnlyReason(s.composer, s.field(u8"title")).empty());
        s.change(u8"title", "test", Invalid);
        const StringView text = u8"title = 'keep'\n";
        s.start(text);
        const auto* original = s.composer.opts;
        const StringView value = u8"test";
        const StringView unsupported[] = {u8"debug", u8"import", u8"color16", u8"unknown"};
        for (const auto key : unsupported) {
            STD_INSIST(saveSetting(s.composer, {key, {}, false}, &value, text, true, s.error) == Invalid);
            STD_INSIST(!s.error.empty() && s.composer.opts == original && s.listener.calls == 0);
        }
        STD_INSIST(StringView(OnDisk(s.path).bytes) == text);
        s.checkFiles();
    }

    STD_TEST(CommandLineAndSchemeOverridesBlockEditsAndResetsButNotChildArguments) {
        Store s;
        char border[] = "-border", width[] = "5", optical[] = "+optical", theme[] = "-colorScheme", classic[] = "classic";
        char execute[] = "-e", child[] = "echo", title[] = "-title";
        s.start(u8"border = 7\noptical = true\ncolor15 = '#123456'\n", border, width, optical, theme, classic, execute, child, title);
        STD_INSIST(s.composer.opts->border == 5 && !s.composer.opts->optical);
        const StringView blocked[] = {u8"border", u8"optical", u8"colorScheme", u8"bg", u8"fg"};
        for (auto key : blocked) {
            STD_INSIST(settingReadOnlyReason(s.composer, s.field(key)) == u8"Set on the command line");
        }
        for (int i = 0; i < 16; ++i) {
            StringBuilder key;
            key << StringView(u8"color") << i;
            STD_INSIST(settingReadOnlyReason(s.composer, s.field(key)) == u8"Set on the command line");
        }
        s.change(u8"border", "6", Invalid);
        s.change(u8"optical", nullptr, Invalid);
        s.change(u8"color15", "#abcdef", Invalid);
        STD_INSIST(settingReadOnlyReason(s.composer, s.field(u8"cr")).empty());
        s.change(u8"cr", "#c0ffee");
        s.change(u8"title", "Child");
        STD_INSIST(s.composer.opts->vt.cr.red == 0xc0 && s.composer.opts->vt.title == u8"Child");
    }

    STD_TEST(AnInvalidFileValueCannotHideBehindACommandLineOverride) {
        Store s;
        char border[] = "-border", width[] = "5";
        s.start(u8"border = 3001\n", border, width);
        STD_INSIST(s.composer.opts->border == 5);
        s.change(u8"title", "changed", Invalid);
        s.checkFiles();
    }

    STD_TEST(EnvironmentOverridesAndStructuralTemplatesCannotBeOverwritten) {
        if (!inChild(_ctx, name())) {
            return;
        }
        STD_INSIST(setenv("TERMINAL_FONT_SIZE", "31", 1) == 0);
        STD_INSIST(setenv("SETTING_KEY", "border", 1) == 0);
        STD_INSIST(setenv("SETTING_HEADER", "\n[other]", 1) == 0);
        STD_INSIST(setenv("SETTING_LINE", "\n# extra", 1) == 0);
        STD_INSIST(setenv("SETTING_SECRET", "private-value", 1) == 0);
        Store s;
        s.start(u8"fontsize = 17\n'${SETTING_KEY}' = 9\n");
        STD_INSIST(s.composer.opts->fontsize == 31 && s.composer.opts->border == 9);
        STD_INSIST(settingReadOnlyReason(s.composer, s.field(u8"fontsize")) == u8"Set by environment");
        s.change(u8"fontsize", "22", Invalid);
        s.change(u8"fontsize", nullptr, Invalid);
        s.change(u8"border", "4", Invalid);
        STD_INSIST(StringView(s.error).search(u8"Edit this template in the config file"));
        TomlAssignment missing{u8"border"};
        STD_INSIST(!locateSetting(*s.pool, u8"# ${SETTING_HEADER}\n", missing));
        TomlAssignment nested{u8"border"};
        STD_INSIST(!locateSetting(*s.pool, u8"# ${SETTING_HEADER}\nborder = 5\n", nested));
        TomlAssignment shifted{u8"border"};
        STD_INSIST(!locateSetting(*s.pool, u8"# ${SETTING_LINE}\nborder = 5\n", shifted));
        put(s.path, u8"colorScheme = '${SETTING_SECRET}'\n");
        s.read();
        s.change(u8"title", "changed", Invalid);
        STD_INSIST(!StringView(s.error).search(u8"private-value"));
        s.checkFiles();
    }

    STD_TEST(DuplicateDecodedKeysAndBrokenTailsCannotBePatched) {
        Store s;
        s.start(u8"border = 4\n");
        const StringView bad[] = {u8"border = 4\n\"bord\\u0065r\" = 7\n", u8"border = 4\nbad = [", u8"border.width = 6\n", u8"[border]\nwidth = 2\n"};
        for (const auto text : bad) {
            put(s.path, text);
            s.read();
            s.change(u8"border", "5", Invalid);
        }
        s.checkFiles();
    }

    STD_TEST(ExternalEditsAndEmptyFileExistenceBothInvalidateDrafts) {
        Store s;
        s.start(u8"border = 4\n");
        put(s.path, u8"border = 6\n");
        s.change(u8"border", "9", Conflict);
        STD_INSIST(StringView(s.error).search(u8"Config changed on disk"));
        STD_INSIST(s.composer.opts->border == 4);
        s.composer.config->reload();
        s.read();
        STD_INSIST(s.composer.opts->border == 6);
        s.change(u8"border", nullptr);
        s.read();
        STD_INSIST(s.existed && s.bytes.empty());
        STD_INSIST(unlink(s.path.cStr()) == 0);
        s.change(u8"border", "5", Conflict);
        s.read();
        STD_INSIST(!s.existed && s.bytes.empty());
        put(s.path, u8"");
        s.change(u8"border", "5", Conflict);
        s.checkFiles();
    }

    STD_TEST(LinksDirectoriesAndFifosAreNeverReadOrReplaced) {
        if (!inChild(_ctx, name())) {
            return;
        }
        Store s;
        const StringView original = u8"border = 3\n";
        s.start(original);
        STD_INSIST(rename(s.path.cStr(), s.base.cStr()) == 0);
        const auto refuse = [&](bool linked) {
            Buffer bytes;
            bool existed;
            StringBuilder error;
            STD_INSIST(!readSettingsFile(s.path, bytes, existed, error) && !error.empty());
            if (linked) {
                STD_INSIST(StringView(error).search(u8"Edit the linked file directly"));
            }
            s.change(u8"border", "5", WriteFailed);
            STD_INSIST(StringView(OnDisk(s.base).bytes) == original);
        };
        STD_INSIST(symlink("base.toml", s.path.cStr()) == 0);
        refuse(true);
        STD_INSIST(unlink(s.path.cStr()) == 0);
        STD_INSIST(symlink("absent.toml", s.path.cStr()) == 0);
        refuse(true);
        STD_INSIST(unlink(s.path.cStr()) == 0);
        STD_INSIST(link(s.base.cStr(), s.path.cStr()) == 0);
        refuse(true);
        STD_INSIST(unlink(s.path.cStr()) == 0);
        STD_INSIST(mkfifo(s.path.cStr(), 0600) == 0);
        refuse(false);
        STD_INSIST(unlink(s.path.cStr()) == 0);
        STD_INSIST(mkdir(s.path.cStr(), 0700) == 0);
        refuse(false);
        STD_INSIST(rmdir(s.path.cStr()) == 0);
        STD_INSIST(!readSettingsFile(u8"/dev/null", s.bytes, s.existed, s.error));
        s.checkFiles();
    }

    STD_TEST(LockedFilesConflictAndAnUnwritableDirectoryLeavesNoPartialEdit) {
        if (!inChild(_ctx, name())) {
            return;
        }
        Store s;
        s.start(u8"border = 3\n");
        {
            ScopedFD locked(open(s.path.cStr(), O_RDONLY));
            STD_INSIST(locked.get() >= 0 && flock(locked.get(), LOCK_EX | LOCK_NB) == 0);
            s.change(u8"border", "8", Conflict);
        }
        {
            STD_INSIST(chmod(s.path.cStr(), 0000) == 0);
            STD_DEFER { chmod(s.path.cStr(), 0600); };
            Buffer unreadable;
            bool existed;
            STD_INSIST(!readSettingsFile(s.path, unreadable, existed, s.error) && !s.error.empty());
            const StringView value = u8"8";
            STD_INSIST(saveSetting(s.composer, s.field(u8"border"), &value, s.bytes, true, s.error) == WriteFailed);
        }
        STD_INSIST(s.listener.calls == 0 && StringView(OnDisk(s.path).bytes) == u8"border = 3\n");
        {
            STD_INSIST(chmod(s.dir.cStr(), 0500) == 0);
            STD_DEFER { chmod(s.dir.cStr(), 0700); };
            STD_INSIST(access(s.dir.cStr(), W_OK) != 0);
            s.change(u8"border", "8", WriteFailed);
        }
        s.checkFiles();
        s.change(u8"border", "8");
        STD_INSIST(s.composer.opts->border == 8);
    }
}

#endif
