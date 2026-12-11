/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#pragma once

namespace stl {
    class ObjPool;
}

struct Composer;

// macOS-only, pool-owned snippet palette for cmd+k.
void createQuickAccessUi(stl::ObjPool& owner, Composer& composer);
