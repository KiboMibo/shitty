/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#pragma once

#if defined(__APPLE__)

#include <std/lib/vector.h>
#include <std/str/view.h>
#include <std/sys/types.h>

namespace stl {
    class Buffer;
    class ObjPool;
    class StringBuilder;
}

struct Composer;
struct Options;
struct TomlAssignment;

struct SettingInfo {
    stl::StringView key, help;
    bool flag;
};

void collectSettings(stl::Vector<SettingInfo>& out);

struct SettingRow {
    stl::StringView section, key;
};

extern const SettingRow settingRows[];
extern const size_t settingRowCount;

enum class SettingKind : u8 {
    Flag,
    Integer,
    Choice,
    Color,
    Text,
    List,
    Unavailable,
};

struct SettingValue {
    SettingKind kind;
    long min = 0, max = 0;
    stl::StringView choices;
};

// Replaces out with the editable spelling. Choice names are comma-separated,
// or empty for colorScheme, whose names come from TerminalColorScheme.
SettingValue settingValue(const Options& opts, const SettingInfo& info, stl::StringBuilder& out);

stl::StringView settingReadOnlyReason(const Composer& composer, const SettingInfo& info);
bool locateSetting(stl::ObjPool& pool, stl::StringView text, TomlAssignment& assignment);
bool readSettingsFile(stl::StringView path, stl::Buffer& bytes, bool& existed, stl::StringBuilder& error);

enum class SettingsStatus : u8 {
    Saved,
    Unchanged,
    Invalid,
    Conflict,
    WriteFailed,
    ReloadFailed,
};

// Called on the UI thread. A null value removes the override. Keep the
// original file bytes from readSettingsFile alive across this call.
SettingsStatus saveSetting(Composer& composer, const SettingInfo& info, const stl::StringView* value,
                           stl::StringView expectedFile, bool existed, stl::StringBuilder& error);

#endif
