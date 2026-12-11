/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#include "command_snippet.h"

using namespace stl;

bool parseSnippet(StringView text, StringView& name, StringView& command) {
    StringView parsedName;
    StringView parsedCommand;
    if (!text.split('=', parsedName, parsedCommand)) {
        return false;
    }

    size_t first = 0;
    size_t last = parsedName.length();
    while (first < last && (parsedName[first] == ' ' || parsedName[first] == '\t')) {
        ++first;
    }
    while (last > first && (parsedName[last - 1] == ' ' || parsedName[last - 1] == '\t')) {
        --last;
    }
    if (first == last) {
        return false;
    }

    bool nonblank = false;
    for (const u8 byte : parsedCommand) {
        if ((byte < 0x20 && byte != '\t') || byte == 0x7f) {
            return false;
        }
        if (byte != ' ' && byte != '\t') {
            nonblank = true;
        }
    }
    if (!nonblank) {
        return false;
    }

    name = StringView(parsedName.data() + first, last - first);
    command = parsedCommand;
    return true;
}
