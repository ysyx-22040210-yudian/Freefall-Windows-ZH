# Opus uses CMP0091 OLD. Ninja otherwise appends /MD after Rust's /MT.
# Only the bundled C Opus project needs this adjustment on this machine.
if(CMAKE_CURRENT_SOURCE_DIR MATCHES "/audiopus_sys-[^/]+/opus$")
    set(CMAKE_C_FLAGS_RELEASE "/MT /O2 /Ob2 /DNDEBUG" CACHE STRING "Static CRT for release Opus" FORCE)
endif()
