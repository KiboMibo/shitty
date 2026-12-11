/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#include "command_snippet.h"

#include <std/tst/ut.h>

using namespace stl;

STD_TEST_SUITE(CommandSnippet) {
    STD_TEST(FirstSeparatorTrimsTheNameAndPreservesTheCommand) {
        const StringView text(u8" \t build release \t = \tNAME=value=tail\t ");
        StringView name;
        StringView command;

        STD_INSIST(parseSnippet(text, name, command));
        STD_INSIST(name == StringView(u8"build release"));
        STD_INSIST(command == StringView(u8" \tNAME=value=tail\t "));
        STD_INSIST(name.data() == text.data() + 3);
        STD_INSIST(command.data() == text.memChr('=') + 1);
    }

    STD_TEST(NameTrimmingOnlyRemovesAsciiSpacesAndTabs) {
        StringView name;
        StringView command;

        STD_INSIST(parseSnippet(StringView(u8" \t\u00a0name\u00a0\t =echo ok"), name, command));
        STD_INSIST(name == StringView(u8"\u00a0name\u00a0"));
        STD_INSIST(command == StringView(u8"echo ok"));
    }

    STD_TEST(TabsAndUtf8CommandBytesArePreserved) {
        StringView name;
        StringView command;

        STD_INSIST(parseSnippet(StringView(u8"unicode=echo\tпривет 世界\t "), name, command));
        STD_INSIST(name == StringView(u8"unicode"));
        STD_INSIST(command == StringView(u8"echo\tпривет 世界\t "));
    }

    STD_TEST(MalformedPairsLeaveBothOutputsUntouched) {
        const StringView invalid[] = {
            StringView(), StringView(u8"name"), StringView(u8"=echo ok"),
            StringView(u8" \t =echo ok"), StringView(u8"name="), StringView(u8"name= \t "),
        };
        const StringView oldName(u8"old name");
        const StringView oldCommand(u8"old command");
        for (const StringView text : invalid) {
            StringView name = oldName;
            StringView command = oldCommand;
            STD_INSIST(!parseSnippet(text, name, command));
            STD_INSIST(name.data() == oldName.data() && name.length() == oldName.length());
            STD_INSIST(command.data() == oldCommand.data() && command.length() == oldCommand.length());
        }
    }

    STD_TEST(CommandControlsLeaveBothOutputsUntouched) {
        const u8 controls[] = {
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07,
            0x08, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
            0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17,
            0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x7f,
        };
        const StringView oldName(u8"old name");
        const StringView oldCommand(u8"old command");
        for (const u8 control : controls) {
            u8 text[] = u8"name=echo?hidden";
            text[9] = control;
            StringView name = oldName;
            StringView command = oldCommand;
            STD_INSIST(!parseSnippet(StringView(text, sizeof(text) - 1), name, command));
            STD_INSIST(name.data() == oldName.data() && name.length() == oldName.length());
            STD_INSIST(command.data() == oldCommand.data() && command.length() == oldCommand.length());
        }
    }
}
