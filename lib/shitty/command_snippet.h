/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#pragma once

#include <std/str/view.h>

// Splits name=command, trimming ASCII spaces/tabs from the name only.
// Blank fields, command ASCII C0 controls except HT, and DEL fail without
// changing either output.
// Successful outputs borrow the input's storage.
bool parseSnippet(stl::StringView text, stl::StringView& name, stl::StringView& command);
