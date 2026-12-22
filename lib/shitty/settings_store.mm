/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#include "settings_store.h"

#if defined(__APPLE__)

#include "brand.h"
#include "composer.h"
#include "configuration.h"
#include "input_remap.h"
#include "options.h"
#include "quick_hotkey_chord.h"
#include "toml.h"

#include <lib/vterm/num.h>

#include <std/alg/defer.h>
#include <std/ios/in_fd.h>
#include <std/str/builder.h>
#include <std/sys/fd.h>
#include <std/sys/throw.h>

#import <Foundation/Foundation.h>

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/stat.h>
#include <unistd.h>

using namespace stl;

const SettingRow settingRows[] = {
    {u8"Appearance", u8"colorScheme"},
    {u8"Appearance", u8"font"},
    {u8"Appearance", u8"fontsize"},
    {u8"Appearance", u8"optical"},
    {u8"Appearance", u8"soft"},
    {u8"Appearance", u8"boldColors"},
    {u8"Appearance", u8"backgroundOpacity"},
    {u8"Appearance", u8"sidebarOpacity"},
    {u8"Appearance", u8"backgroundBlur"},
    {u8"Appearance", u8"syncColors"},
    {u8"Appearance", u8"sidebarColor"},
    {u8"Appearance", u8"bg"},
    {u8"Appearance", u8"fg"},
    {u8"Appearance", u8"cr"},
    {u8"Appearance", u8"rv"},
    {u8"Appearance", u8"showWraps"},
    {u8"Appearance", u8"unicodeWidths"},

    {u8"Window & Tabs", u8"tabs"},
    {u8"Window & Tabs", u8"tabBar"},
    {u8"Window & Tabs", u8"panes"},
    {u8"Window & Tabs", u8"layeredWindow"},
    {u8"Window & Tabs", u8"autoHideChrome"},
    {u8"Window & Tabs", u8"transparentTitlebar"},
    {u8"Window & Tabs", u8"no-decorations"},
    {u8"Window & Tabs", u8"border"},
    {u8"Window & Tabs", u8"geometry"},
    {u8"Window & Tabs", u8"title"},
    {u8"Window & Tabs", u8"titleFallback"},
    {u8"Window & Tabs", u8"maximized"},
    {u8"Window & Tabs", u8"fullscreen"},
    {u8"Window & Tabs", u8"sidebarWidth"},
    {u8"Window & Tabs", u8"sidebarTabTint"},
    {u8"Window & Tabs", u8"sidebarTabColor"},
    {u8"Window & Tabs", u8"sidebarTabOpacity"},
    {u8"Window & Tabs", u8"panelGap"},
    {u8"Window & Tabs", u8"panelRadius"},
    {u8"Window & Tabs", u8"paneDividerWidth"},
    {u8"Window & Tabs", u8"paneDividerColor"},

    {u8"Behavior", u8"shell"},
    {u8"Behavior", u8"directory"},
    {u8"Behavior", u8"login"},
    {u8"Behavior", u8"shellIntegration"},
    {u8"Behavior", u8"promptEditor"},
    {u8"Behavior", u8"naturalEditing"},
    {u8"Behavior", u8"altScroll"},
    {u8"Behavior", u8"autoCopy"},
    {u8"Behavior", u8"altSendsEscape"},
    {u8"Behavior", u8"modifyOtherKeys"},
    {u8"Behavior", u8"kittyCtrlBaseLayout"},
    {u8"Behavior", u8"saveLines"},
    {u8"Behavior", u8"remap"},
    {u8"Behavior", u8"uriScheme"},
    {u8"Behavior", u8"allowOsc52Read"},
    {u8"Behavior", u8"allowWindowOps"},
    {u8"Behavior", u8"osc52Select"},
    {u8"Behavior", u8"verbose"},
    {u8"Behavior", u8"bookmarksFile"},
    {u8"Behavior", u8"cloneDirectory"},
    {u8"Behavior", u8"teleportLogin"},
    {u8"Behavior", u8"dump"},

    {u8"Snippets", u8"snippet"},

    {u8"Quick Terminal", u8"quick"},
    {u8"Quick Terminal", u8"quickHotkey"},
    {u8"Quick Terminal", u8"quickGeometry"},
    {u8"Quick Terminal", u8"quickCornerRadius"},
    {u8"Quick Terminal", u8"quickRememberFrame"},
    {u8"Quick Terminal", u8"quickFullscreenHotkey"},
    {u8"Quick Terminal", u8"quickCompanion"},

    {u8"Palette", u8"color0"},
    {u8"Palette", u8"color1"},
    {u8"Palette", u8"color2"},
    {u8"Palette", u8"color3"},
    {u8"Palette", u8"color4"},
    {u8"Palette", u8"color5"},
    {u8"Palette", u8"color6"},
    {u8"Palette", u8"color7"},
    {u8"Palette", u8"color8"},
    {u8"Palette", u8"color9"},
    {u8"Palette", u8"color10"},
    {u8"Palette", u8"color11"},
    {u8"Palette", u8"color12"},
    {u8"Palette", u8"color13"},
    {u8"Palette", u8"color14"},
    {u8"Palette", u8"color15"},
};

const size_t settingRowCount = sizeof(settingRows) / sizeof(settingRows[0]);

SettingValue settingValue(const Options& opts, const SettingInfo& info, StringBuilder& out) {
    out.reset();
    const StringView key = info.key;
    const VtConfig& vt = opts.vt;
    const auto flag = [&](bool value) {
        out << (value ? StringView(u8"true") : StringView(u8"false"));
        return SettingValue{.kind = SettingKind::Flag};
    };
    const auto integer = [&](long value, long min, long max) {
        out << value;
        return SettingValue{.kind = SettingKind::Integer, .min = min, .max = max};
    };
    const auto choice = [&](StringView value, StringView choices) {
        out << value;
        return SettingValue{.kind = SettingKind::Choice, .choices = choices};
    };
    const auto color = [&](Color value, bool set = true) {
        if (set) {
            char hex[8];
            snprintf(hex, sizeof(hex), "#%02x%02x%02x", value.red, value.green, value.blue);
            out.append(hex, 7);
        }
        return SettingValue{.kind = SettingKind::Color};
    };
    const auto text = [&](StringView value) {
        out << value;
        return SettingValue{.kind = SettingKind::Text};
    };
    const auto list = [&](const Vector<StringView>& items) {
        for (size_t index = 0; index < items.length(); ++index) {
            if (index != 0) {
                out << StringView(u8"\n");
            }
            out << items[index];
        }
        return SettingValue{.kind = SettingKind::List};
    };

    if (key == u8"colorScheme") {
        return choice(opts.colorSchemeName, {});
    }
    if (key == u8"font") {
        return list(opts.fontnames);
    }
    if (key == u8"fontsize") {
        return integer(opts.fontsize, 1, 255);
    }
    if (key == u8"optical") {
        return flag(opts.optical);
    }
    if (key == u8"soft") {
        return integer(opts.soft, -1, 100);
    }
    if (key == u8"boldColors") {
        return flag(vt.boldColors);
    }
    if (key == u8"backgroundOpacity") {
        return integer(opts.backgroundOpacity, 0, 100);
    }
    if (key == u8"backgroundBlur") {
        return choice(backdropModeName(opts.backgroundBlur), u8"off,blur,glass");
    }
    if (key == u8"syncColors") {
        return flag(opts.syncColors);
    }
    // parse() swaps the active colors for reverse video. Edit the source pair.
    if (key == u8"bg") {
        return color(opts.rv ? vt.fg : vt.bg);
    }
    if (key == u8"fg") {
        return color(opts.rv ? vt.bg : vt.fg);
    }
    if (key == u8"cr") {
        return color(vt.cr);
    }
    if (key == u8"rv") {
        return flag(opts.rv);
    }
    if (key == u8"showWraps") {
        return flag(opts.showWraps);
    }
    if (key == u8"unicodeWidths") {
        return integer(opts.unicodeWidthsSetting, 0, 99);
    }

    if (key == u8"tabs") {
        return flag(opts.tabs);
    }
    if (key == u8"tabBar") {
        return choice(opts.tabBarName, u8"top,sidebar");
    }
    if (key == u8"panes") {
        return flag(opts.panes);
    }
    if (key == u8"layeredWindow") {
        return flag(opts.layeredWindow);
    }
    if (key == u8"autoHideChrome") {
        return flag(opts.autoHideChrome);
    }
    if (key == u8"transparentTitlebar") {
        return flag(opts.transparentTitlebar);
    }
    if (key == u8"no-decorations") {
        return flag(opts.noDecorations);
    }
    if (key == u8"border") {
        return integer(opts.border, 0, 3000);
    }
    if (key == u8"geometry") {
        out << opts.nCols << StringView(u8"x") << opts.nRows;
        return {.kind = SettingKind::Text};
    }
    if (key == u8"title") {
        return text(vt.title);
    }
    if (key == u8"titleFallback") {
        return choice(opts.titleFallbackProcess ? "process" : "none", u8"process,none");
    }
    if (key == u8"maximized") {
        return flag(opts.maximized);
    }
    if (key == u8"fullscreen") {
        return flag(opts.fullscreen);
    }
    if (key == u8"sidebarWidth") {
        return integer(opts.sidebarWidth, 1, 3000);
    }
    if (key == u8"sidebarColor") {
        return color(opts.sidebarColor, opts.sidebarColorSet);
    }
    if (key == u8"sidebarOpacity") {
        return integer(opts.sidebarOpacity, 0, 100);
    }
    if (key == u8"sidebarTabTint") {
        return integer(opts.sidebarTabTint, 0, 100);
    }
    if (key == u8"sidebarTabColor") {
        return color(opts.sidebarTabColor, opts.sidebarTabColorSet);
    }
    if (key == u8"sidebarTabOpacity") {
        return integer(opts.sidebarTabOpacity, 0, 100);
    }
    if (key == u8"panelGap") {
        return integer(opts.panelGap, 0, 100);
    }
    if (key == u8"panelRadius") {
        return integer(opts.panelRadius, 0, 100);
    }
    if (key == u8"paneDividerWidth") {
        return integer(opts.paneDividerWidth, 0, 3000);
    }
    if (key == u8"paneDividerColor") {
        return color(opts.paneDividerColor);
    }

    if (key == u8"shell") {
        return text(opts.shell);
    }
    if (key == u8"directory") {
        return text(opts.directory);
    }
    if (key == u8"login") {
        return flag(opts.login);
    }
    if (key == u8"shellIntegration") {
        return flag(opts.shellIntegration);
    }
    if (key == u8"promptEditor") {
        return flag(vt.promptEditor);
    }
    if (key == u8"naturalEditing") {
        return flag(opts.naturalEditing);
    }
    if (key == u8"altScroll") {
        return flag(vt.altScrollMode);
    }
    if (key == u8"autoCopy") {
        return flag(vt.autoCopyMode);
    }
    if (key == u8"altSendsEscape") {
        return flag(vt.altSendsEscape);
    }
    if (key == u8"modifyOtherKeys") {
        return integer(vt.modifyOtherKeys, 0, 2);
    }
    if (key == u8"kittyCtrlBaseLayout") {
        return flag(vt.kittyCtrlBaseLayout);
    }
    if (key == u8"saveLines") {
        return integer(vt.saveLines, 0, 50000);
    }
    if (key == u8"remap") {
        return list(opts.remaps);
    }
    if (key == u8"snippet") {
        for (size_t index = 0; index < opts.snippets.length(); ++index) {
            if (index) {
                out << StringView(u8"\n");
            }
            out << opts.snippets[index].name << StringView(u8"=") << opts.snippets[index].command;
        }
        return {.kind = SettingKind::List};
    }
    if (key == u8"uriScheme") {
        return list(opts.uriSchemes);
    }
    if (key == u8"allowOsc52Read") {
        return flag(vt.allowOsc52Read);
    }
    if (key == u8"allowWindowOps") {
        return flag(vt.allowWindowOps);
    }
    if (key == u8"osc52Select") {
        return choice(vt.osc52SelectClipboard ? "clipboard" : "primary", u8"primary,clipboard");
    }
    if (key == u8"verbose") {
        return flag(vt.verbose);
    }
    if (key == u8"bookmarksFile") {
        return text(opts.bookmarksFile);
    }
    if (key == u8"cloneDirectory") {
        return text(opts.cloneDirectory);
    }
    if (key == u8"teleportLogin") {
        return text(opts.teleportLogin);
    }
    if (key == u8"dump") {
        return text(vt.dump);
    }

    if (key == u8"quick") {
        return flag(opts.quick);
    }
    if (key == u8"quickHotkey") {
        return text(opts.quickHotkey);
    }
    if (key == u8"quickGeometry") {
        const auto dimension = [&](plt::QuickGeometryDim dim) {
            out << dim.value;
            if (dim.percent) {
                out << StringView(u8"%");
            }
        };
        dimension(opts.quickGeometry.width);
        out << StringView(u8"x");
        dimension(opts.quickGeometry.height);
        out << StringView(u8"+");
        dimension(opts.quickGeometry.x);
        out << StringView(u8"+");
        dimension(opts.quickGeometry.y);
        return {.kind = SettingKind::Text};
    }
    if (key == u8"quickCornerRadius") {
        return integer(opts.quickCornerRadius, 0, 1000);
    }
    if (key == u8"quickRememberFrame") {
        return flag(opts.quickRememberFrame);
    }
    if (key == u8"quickFullscreenHotkey") {
        return text(opts.quickFullscreenHotkey);
    }
    if (key == u8"quickCompanion") {
        return text(opts.quickCompanion);
    }

    if (key.startsWith(u8"color")) {
        const StringView number = key.suffix(key.length() - 5);
        u64 index;
        if (parseU64(number, index) && index < AnsiPalette::colorCount && number.length() == (index < 10 ? 1 : 2)) {
            return color(vt.palette[index]);
        }
    }
    return {.kind = SettingKind::Unavailable};
}

namespace {
    bool onCommandLine(const Options& opts, StringView key) {
        for (const StringView argument : opts.commandLineKeys) {
            if (argument == key) {
                return true;
            }
        }
        return false;
    }
}

StringView settingReadOnlyReason(const Composer& composer, const SettingInfo& info) {
    if (!composer.config || !composer.opts || composer.opts->configPath.empty() || composer.opts->configPath.memChr(0)) {
        return u8"No config file path available";
    }
    const Options& opts = *composer.opts;
    const StringView key = info.key;
    const bool schemeColor = key == u8"bg" || key == u8"fg" || key.startsWith(u8"color");
    if (onCommandLine(opts, key) || (schemeColor && onCommandLine(opts, u8"colorScheme"))) {
        return u8"Set on the command line";
    }
    if (key == u8"fontsize" && getenv((const char*)composer.brand->fontSizeEnvironment().data())) {
        return u8"Set by environment";
    }
    if (opts.syncColors && (key == u8"bg" || key == u8"fg")) {
        return u8"Synced from lower glass";
    }
    const auto* items = key == u8"font" ? &opts.fontnames : key == u8"remap" ? &opts.remaps : key == u8"uriScheme" ? &opts.uriSchemes : nullptr;
    if (items) {
        for (const StringView item : *items) {
            if (item.memChr('\n') || item.memChr('\r')) {
                return u8"Edit this multiline list in the config file";
            }
        }
    }
    return {};
}

namespace {
    // The UI and the writer use the same read path. A writer keeps its
    // advisory lock through rename and checks for non-cooperating editors
    // by comparing the inode and bytes again just before the rename.
    struct ConfigFile {
        const char* path;
        Buffer& bytes;
        StringBuilder& error;
        ScopedFD fd{};
        struct stat original{};
        SettingsStatus failure = SettingsStatus::WriteFailed;

        bool systemError() {
            error << StringView(strerror(errno));
            return false;
        }

        bool conflict(StringView reason = u8"Config changed on disk") {
            failure = SettingsStatus::Conflict;
            error << reason;
            return false;
        }

        bool read(bool lock) {
            bytes.reset();
            if (::lstat(path, &original) < 0) {
                return errno == ENOENT || systemError();
            }
            if (S_ISLNK(original.st_mode) || (S_ISREG(original.st_mode) && original.st_nlink > 1)) {
                error << StringView(u8"Edit the linked file directly");
                return false;
            }
            if (!S_ISREG(original.st_mode) || original.st_uid != geteuid()) {
                error << StringView(u8"Expected a regular config file owned by you");
                return false;
            }
            ScopedFD(::open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK)).xchg(fd);
            if (fd.get() < 0) {
                return errno == ENOENT || errno == ELOOP ? conflict() : systemError();
            }
            if (lock && ::flock(fd.get(), LOCK_EX | LOCK_NB) < 0) {
                return errno == EWOULDBLOCK ? conflict(u8"Config file is busy") : systemError();
            }
            return readBytes();
        }

        bool matches(const struct stat& file) const {
            return file.st_dev == original.st_dev && file.st_ino == original.st_ino && file.st_nlink == 1 &&
                   file.st_uid == original.st_uid && file.st_gid == original.st_gid && file.st_mode == original.st_mode;
        }

        bool readBytes() {
            struct stat file;
            if (::fstat(fd.get(), &file) < 0) {
                return systemError();
            }
            if (!matches(file)) {
                return conflict();
            }
            try {
                FDInput(fd).readAll(bytes);
            } catch (Exception& problem) {
                bytes.reset();
                error << problem.description();
                return false;
            }
            if (::lstat(path, &file) < 0) {
                return errno == ENOENT ? conflict() : systemError();
            }
            return (matches(file) && (size_t)file.st_size == bytes.used()) || conflict();
        }

        bool replace(const Composer& composer, StringView key, StringView expected, StringView content);
    };

    bool encodeValue(SettingValue type, StringView value, StringBuilder& out, StringBuilder& error) {
        out.reset();
        if (type.kind == SettingKind::Integer) {
            value = value.stripSpace();
            while (value.startsWith(u8"\t")) {
                value = value.suffix(value.length() - 1).stripSpace();
            }
            while (value.endsWith(u8"\t")) {
                value = value.prefix(value.length() - 1).stripSpace();
            }
            i64 number;
            if (!parseI64(value, number) || number < type.min || number > type.max) {
                error << StringView(u8"Enter an integer from ") << type.min << StringView(u8" to ") << type.max;
                return false;
            }
            out << number;
        } else if (type.kind == SettingKind::Flag) {
            if (value != u8"true" && value != u8"false") {
                error << StringView(u8"Expected true or false");
                return false;
            }
            out << value;
        } else if (type.kind == SettingKind::List) {
            out << StringView(u8"[");
            while (!value.empty()) {
                StringView line;
                if (value.split('\n', line, value)) {
                    line = line.stripCr();
                } else {
                    line = value;
                    value = {};
                }
                if (!line.empty()) {
                    if (out.used() > 1) {
                        out << StringView(u8", ");
                    }
                    tomlString(line, out);
                }
            }
            out << StringView(u8"]");
        } else {
            if (!type.choices.empty()) {
                StringView rest = type.choices, choice;
                while (rest.split(',', choice, rest)) {
                    if (choice == value) {
                        rest = choice;
                        break;
                    }
                }
                if (rest != value) {
                    error << StringView(u8"Choose one of: ") << type.choices;
                    return false;
                }
            }
            tomlString(value, out);
        }
        return true;
    }

    void splice(StringView text, const TomlAssignment& assignment, StringView encoded, StringBuilder& out) {
        if (encoded.empty()) {
            // Reset keeps a trailing comment as a line of its own.
            size_t end = assignment.valueEnd;
            while (end < text.length() && (text[end] == ' ' || text[end] == '\t')) {
                ++end;
            }
            if (end < text.length() && text[end] == '\r') {
                ++end;
            }
            if (end < text.length() && text[end] == '\n') {
                ++end;
            }
            out << text.prefix(assignment.lineBegin) << text.suffix(text.length() - end);
            return;
        }
        StringView newline;
        if (assignment.found) {
            out << text.prefix(assignment.valueBegin);
        } else {
            const u8* lf = text.memChr('\n');
            newline = lf && lf != text.data() && lf[-1] == '\r' ? StringView(u8"\r\n") : StringView(u8"\n");
            const StringView before = text.prefix(assignment.insertAt);
            out << before;
            if (!before.empty() && before.back() != '\n' && before != u8"\uFEFF") {
                out << newline;
            }
            out << assignment.key << StringView(u8" = ");
        }
        // The loader expands variables before it decodes TOML escapes.
        while (const u8* token = encoded.search(u8"${")) {
            out << StringView(encoded.data(), token) << StringView(u8"\\u0024{");
            encoded = StringView(token + 2, encoded.end());
        }
        out << encoded << newline << text.suffix(text.length() - (assignment.found ? assignment.valueEnd : assignment.insertAt));
    }

    bool validate(const Composer& composer, StringView key, char* path, StringBuilder& error) {
        ObjPool::Ref pool = ObjPool::fromMemory();
        char program[] = "terminal", config[] = "-config";
        char* argv[] = {program, config, path, nullptr};
        const Options* candidate;
        try {
            candidate = Options::create(*pool, *composer.brand, argv, 3, OptionsLoad::Reload, composer.desktopLaunch);
        } catch (Exception& problem) {
            // Never display parser diagnostics: they may contain expanded values.
            const StringView message = problem.description();
            if (message.startsWith(u8"config import")) {
                error << StringView(u8"Check that imported config files exist and are readable");
            } else if (message.startsWith(u8"-geometry:")) {
                error << StringView(u8"Invalid geometry. Enter columns x rows, for example 80x24");
            } else if (message.startsWith(u8"-quickGeometry:")) {
                error << StringView(u8"Invalid quick geometry. Enter width x height + x + y, for example 90%x75%+5%+10%");
            } else if (message.startsWith(u8"-colorScheme:")) {
                error << StringView(u8"Unknown color scheme");
            } else if (message.startsWith(u8"-snippet:")) {
                error << StringView(u8"Invalid snippet. Use one name=command entry per line");
            } else if (message.startsWith(u8"-quickHotkey:")) {
                error << StringView(u8"Enter a shortcut with a modifier");
            } else if (message.endsWith(u8"expected hex RGB color")) {
                error << StringView(u8"Enter an RGB color, for example #112233");
            } else {
                error << StringView(u8"Invalid configuration. Check the config file and its imports");
            }
            return false;
        }
        if (key == u8"remap" && !validRemaps(candidate->remaps)) {
            error << StringView(u8"Invalid remap. Use a rule such as ctrl+b=ctrl+d");
            return false;
        }
        if (key == u8"quickHotkey" || (key == u8"quickFullscreenHotkey" && !candidate->quickFullscreenHotkey.empty())) {
            const StringView chord = key == u8"quickHotkey" ? candidate->quickHotkey : candidate->quickFullscreenHotkey;
            u32 modifiers, keyCode;
            if (!parseQuickHotkey(chord, modifiers, keyCode) || !modifiers) {
                error << StringView(u8"Enter a shortcut with a modifier");
                return false;
            }
        }
        return true;
    }

    bool createDirectory(StringView directory, StringBuilder& error) {
        @autoreleasepool {
            NSFileManager* manager = [NSFileManager defaultManager];
            NSString* path = [manager stringWithFileSystemRepresentation:(const char*)directory.data() length:directory.length()];
            if (!path || ![manager createDirectoryAtPath:path withIntermediateDirectories:YES attributes:@{NSFilePosixPermissions: @0700} error:nil]) {
                error << StringView(u8"Cannot create the config directory. Check permissions");
                return false;
            }
        }
        return true;
    }

    bool ConfigFile::replace(const Composer& composer, StringView key, StringView expected, StringView content) {
        const bool existed = fd.get() >= 0;
        const StringView filename(path);
        size_t slash = filename.length();
        while (slash && filename[slash - 1] != '/') {
            --slash;
        }
        const StringView directory = filename.prefix(slash);
        if (!existed && !directory.empty() && !onCommandLine(*composer.opts, u8"config") && !createDirectory(directory, error)) {
            return false;
        }
        StringBuilder temporary;
        temporary << directory << StringView(u8".settings.XXXXXX");
        char* name = temporary.cStr();
        ScopedFD output(::mkstemp(name));
        if (output.get() < 0) {
            return systemError();
        }
        STD_DEFER {
            if (name) {
                ::unlink(name);
            }
        };
        struct stat temp;
        if (::fstat(output.get(), &temp) < 0 || ::fchmod(output.get(), 0600) < 0) {
            return systemError();
        }
        // Options::create and rename both use a path. Check it still names
        // the private file we wrote before handing it to either of them.
        const auto sameTemp = [&] {
            struct stat file;
            if (::lstat(name, &file) < 0) {
                return systemError();
            }
            if (file.st_dev != temp.st_dev || file.st_ino != temp.st_ino) {
                name = nullptr; // The replacement isn't ours to unlink.
            }
            if (!name || file.st_nlink != 1 || file.st_uid != temp.st_uid || (size_t)file.st_size != content.length()) {
                error << StringView(u8"Temporary config file changed on disk");
                return false;
            }
            return true;
        };
        try {
            size_t written = 0;
            while (written < content.length()) {
                const size_t count = output.write(content.data() + written, content.length() - written);
                if (count == 0) {
                    error << StringView(u8"Incomplete config file write");
                    return false;
                }
                written += count;
            }
            if (!sameTemp()) {
                return false;
            }
            if (!validate(composer, key, name, error)) {
                failure = SettingsStatus::Invalid;
                return false;
            }
            // A temporary file can inherit a different group. Apply the
            // original access rights only after validation, through our fd.
            if (existed && ((temp.st_gid != original.st_gid && ::fchown(output.get(), (uid_t)-1, original.st_gid) < 0) ||
                            ::fchmod(output.get(), original.st_mode & 0777) < 0)) {
                return systemError();
            }
            output.fsync();
            output.close();
        } catch (Exception& problem) {
            error << problem.description();
            return false;
        }
        if (existed) {
            if (::lseek(fd.get(), 0, SEEK_SET) < 0) {
                return systemError();
            }
            bytes.reset();
            if (!readBytes()) {
                return false;
            }
            if (StringView(bytes) != expected) {
                return conflict();
            }
        }
        if (!sameTemp()) {
            return false;
        }
        const int result = existed ? ::rename(name, path) : ::renamex_np(name, path, RENAME_EXCL);
        if (result < 0) {
            return errno == EEXIST ? conflict() : systemError();
        }
        name = nullptr;
        return true;
    }
}

bool readSettingsFile(StringView path, Buffer& bytes, bool& existed, StringBuilder& error) {
    error.reset();
    existed = false;
    if (path.empty() || path.memChr(0)) {
        error << StringView(u8"No config file path available");
        return false;
    }
    Buffer name(path);
    ConfigFile source{name.cStr(), bytes, error};
    if (!source.read(false)) {
        return false;
    }
    existed = source.fd.get() >= 0;
    return true;
}

SettingsStatus saveSetting(Composer& composer, const SettingInfo& info, const StringView* value,
                           StringView expectedFile, bool existed, StringBuilder& error) {
    error.reset();
    Vector<SettingInfo> settings;
    collectSettings(settings);
    const SettingInfo* field = nullptr;
    for (const SettingInfo& setting : settings) {
        if (setting.key == info.key) {
            field = &setting;
            break;
        }
    }
    if (!field) {
        error << StringView(u8"Unknown setting");
        return SettingsStatus::Invalid;
    }
    const StringView key = field->key;
    error << key << StringView(u8": ");
    const StringView reason = settingReadOnlyReason(composer, *field);
    if (!reason.empty()) {
        error << reason;
        return SettingsStatus::Invalid;
    }
    StringBuilder encoded;
    const SettingValue type = settingValue(*composer.opts, *field, encoded);
    if (type.kind == SettingKind::Unavailable) {
        error << StringView(u8"Unavailable setting");
        return SettingsStatus::Invalid;
    }
    Buffer path(composer.opts->configPath);
    Buffer bytes;
    ConfigFile source{path.cStr(), bytes, error};
    if (!source.read(true)) {
        return source.failure;
    }
    if ((source.fd.get() >= 0) != existed || StringView(bytes) != expectedFile) {
        source.conflict();
        return SettingsStatus::Conflict;
    }
    TomlAssignment assignment{.key = key};
    if (!locateSetting(*ObjPool::fromMemory(), expectedFile, assignment)) {
        error << (expectedFile.search(u8"${") ? StringView(u8"Edit this template in the config file") : StringView(u8"Invalid TOML in the config file"));
        return SettingsStatus::Invalid;
    }
    if (assignment.conflict) {
        error << StringView(u8"Conflicting keys in the config file");
        return SettingsStatus::Invalid;
    }
    if (value) {
        if (!encodeValue(type, *value, encoded, error)) {
            return SettingsStatus::Invalid;
        }
    } else {
        if (!assignment.found) {
            error.reset();
            return SettingsStatus::Unchanged;
        }
        encoded.reset();
    }
    StringBuilder changed;
    splice(expectedFile, assignment, StringView(encoded), changed);
    if (StringView(changed) == expectedFile) {
        error.reset();
        return SettingsStatus::Unchanged;
    }
    if (!source.replace(composer, key, expectedFile, StringView(changed))) {
        return source.failure;
    }
    const Options* previous = composer.opts;
    composer.config->reload();
    if (previous == composer.opts) {
        error << StringView(u8"Saved to disk. Reload failed");
        return SettingsStatus::ReloadFailed;
    }
    error.reset();
    return SettingsStatus::Saved;
}

#endif
