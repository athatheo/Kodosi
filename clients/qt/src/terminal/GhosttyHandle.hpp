#pragma once

#include <memory>
#include <type_traits>

namespace kodosi {

template<typename Handle, void (*Free)(Handle)>
struct GhosttyDeleter {
    void operator()(Handle handle) const noexcept { Free(handle); }
};

template<typename Handle, void (*Free)(Handle)>
using GhosttyHandle = std::unique_ptr<std::remove_pointer_t<Handle>, GhosttyDeleter<Handle, Free>>;

}
