/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#pragma once

#if defined(__APPLE__)

namespace stl {
    class ObjPool;
}

struct Composer;

void createSettingsUi(stl::ObjPool& owner, Composer& composer);

#endif
