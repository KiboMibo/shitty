/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#pragma once

#include <std/str/view.h>
#include <std/sys/types.h>

#include <stddef.h>

namespace stl {
    class StringBuilder;
}

enum class TomlType : u8 {
    String,
    Integer,
    Float,
    Boolean,
    OffsetDatetime,
    LocalDatetime,
    LocalDate,
    LocalTime,
};

// SAX sink for parseToml. Events arrive in document order; every callback
// returning false aborts the parse. StringView arguments point into scratch
// storage owned by the parser and are valid only during the callback.
//
// Scalar text is normalized: strings are fully unescaped UTF-8, numbers have
// their underscores stripped, booleans are "true"/"false", datetimes keep
// their source spelling.
struct TomlSink {
    // [path] or [[path]] header; array distinguishes the [[...]] form.
    virtual bool tomlTable(const stl::StringView* path, size_t count, bool array) = 0;
    // Dotted key of the value that follows, relative to the innermost open
    // table or inline table.
    virtual bool tomlKey(const stl::StringView* path, size_t count) = 0;
    virtual bool tomlScalar(TomlType type, stl::StringView text) = 0;
    virtual bool tomlArrayBegin() = 0;
    virtual bool tomlArrayEnd() = 0;
    virtual bool tomlInlineTableBegin() = 0;
    virtual bool tomlInlineTableEnd() = 0;
    virtual void tomlError(size_t line, stl::StringView message) = 0;
};

#if defined(__APPLE__)
// Supply the decoded root key. On success the offsets refer to the original
// bytes, including any BOM. Only splice [valueBegin, valueEnd) if found and
// not in conflict. insertAt precedes the first table or is the end of input.
struct TomlAssignment {
    stl::StringView key;
    size_t lineBegin = 0, valueBegin = 0, valueEnd = 0, insertAt = 0, lineNumber = 0;
    bool found = false, conflict = false, commented = false;
};
#endif

// Parses one whole TOML 1.0 document. Returns false after reporting
// tomlError, or when a callback aborted the parse.
#if defined(__APPLE__)
bool parseToml(stl::StringView text, TomlSink& sink, TomlAssignment* assignment = nullptr);
#else
bool parseToml(stl::StringView text, TomlSink& sink);
#endif

void tomlString(stl::StringView text, stl::StringBuilder& out);
