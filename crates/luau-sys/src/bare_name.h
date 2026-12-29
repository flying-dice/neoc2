// What a bare name is, such as `pears` for `@pears`, for the hosts that have bare packages. `luau-analyze` includes this too, so it needs
// nothing but the standard library.
#pragma once

#include <string_view>

// Whether this is a name that can stand for the alias of that name, without its `@`. The same as `is_valid` in
// `crates/neoc-install/src/names.rs`.
inline bool isBareName(std::string_view name)
{
    constexpr std::string_view allowed = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_.";
    return name.find_first_not_of(allowed) == std::string_view::npos && name.find_first_not_of('.') != std::string_view::npos;
}
