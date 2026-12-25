// Minimal open-source shim for Turnip HAL's libhardware.so DT_NEEDED symbol.
#include <errno.h>

int hw_get_module(const char *id, const void **module) {
    (void)id;
    if (module) *module = 0;
    return -ENOENT;
}
