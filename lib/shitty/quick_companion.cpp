/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#include "quick_companion.h"

#include <std/ios/sys.h>
#include <std/lib/buffer.h>
#include <std/lib/vector.h>
#include <std/str/builder.h>

#include <errno.h>
#include <limits.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

using namespace stl;

extern "C" char** environ;

namespace {

    // Expands a leading "~/" against $HOME. Not the resolveImportPath()
    // already in options.cpp: that helper also resolves a plain relative
    // path against the importing file, which does not apply here - a
    // relative quickCompanion path is simply relative to this process's
    // own working directory, which realpath() resolves on its own - and
    // it is static to options.cpp's translation unit.
    static void expandTilde(StringView raw, StringBuilder& out) {
        if (raw.length() >= 2 && raw[0] == '~' && raw[1] == '/') {
            const char* const home = getenv("HOME");
            if (home != nullptr && home[0] != '\0') {
                out << StringView(home) << StringView(raw.data() + 1, raw.length() - 1);
                return;
            }
        }
        out << raw;
    }

}

bool resolveQuickCompanionConfig(StringView raw, StringView ownConfigPath, StringBuilder& out, bool& selfReference) {
    selfReference = false;

    StringBuilder expanded;
    expandTilde(raw, expanded);

    char resolved[PATH_MAX];
    if (realpath(expanded.cStr(), resolved) == nullptr) {
        return false;
    }

    if (!ownConfigPath.empty()) {
        // ownConfigPath names the file OptionsParser::loadConfigFile()
        // actually read for this process; canonicalize it too rather
        // than trusting it is already realpath-shaped, since a relative
        // -config argument on the command line would not be. It may
        // arrive as a slice of a larger buffer with no NUL at its end,
        // so realpath() gets a terminated copy, not the raw bytes.
        Buffer ownPathBuf{ownConfigPath};
        char ownResolved[PATH_MAX];
        if (realpath(ownPathBuf.cStr(), ownResolved) != nullptr && StringView(ownResolved) == StringView(resolved)) {
            selfReference = true;
            return false;
        }
    }

    out << StringView(resolved);
    return true;
}

pid_t spawnQuickCompanion(StringView quickCompanionRaw, StringView ownConfigPath, bool quick, const char* argv0, StringView identifier) {
    if (quickCompanionRaw.empty()) {
        return -1;
    }
    if (quick) {
        // The recursion guard the header documents: a quick window never
        // spawns one of its own.
        return -1;
    }

    StringBuilder resolvedPath;
    bool selfReference = false;
    if (!resolveQuickCompanionConfig(quickCompanionRaw, ownConfigPath, resolvedPath, selfReference)) {
        sysE << identifier << StringView(u8": quickCompanion: ");
        if (selfReference) {
            sysE << StringView(u8"refers to this process's own config file; not spawning a companion");
        } else {
            sysE << StringView(u8"cannot resolve ") << quickCompanionRaw << StringView(u8"; not spawning a companion");
        }
        sysE << endL;
        return -1;
    }

    // The child's environment is an explicit copy of this process's plus
    // the parent-pid marker, handed to posix_spawnp(). The parent's own
    // environment is never mutated, and posix_spawnp() is safe to call
    // with other threads running - unlike setenv()/fork() (B1).
    char parentPidText[32];
    snprintf(parentPidText, sizeof(parentPidText), "%d", (int)(getpid()));
    StringBuilder marker;
    marker << StringView(quickCompanionParentPidEnvName) << StringView(u8"=") << StringView(parentPidText);

    Vector<char*> envp;
    const size_t nameLength = strlen(quickCompanionParentPidEnvName);
    for (char** entry = environ; *entry != nullptr; ++entry) {
        // An inherited marker must not shadow the fresh one: getenv()
        // answers with the first match, so drop any existing entry.
        if (strncmp(*entry, quickCompanionParentPidEnvName, nameLength) == 0 && (*entry)[nameLength] == '=') {
            continue;
        }
        envp.pushBack(*entry);
    }
    envp.pushBack(marker.cStr());
    envp.pushBack(nullptr);

    char configFlag[] = "-config";
    char* const childArgv[] = {
        const_cast<char*>(argv0),
        configFlag,
        resolvedPath.cStr(),
        nullptr,
    };
    pid_t pid = -1;
    const int error = posix_spawnp(&pid, argv0, nullptr, nullptr, childArgv, envp.mutData());
    if (error != 0) {
        sysE << identifier << StringView(u8": quickCompanion: posix_spawnp() failed: ") << StringView(strerror(error)) << endL;
        return -1;
    }
    return pid;
}
