// Minimal open-source shim for Turnip HAL's libcutils.so DT_NEEDED symbol.
#include <stdint.h>
#include <string.h>
#include <sys/system_properties.h>

int property_get(const char *key, char *value, const char *default_value) {
    int len = __system_property_get(key, value);
    if (len > 0) return len;
    if (default_value) {
        size_t n = strlen(default_value);
        if (n >= PROP_VALUE_MAX) n = PROP_VALUE_MAX - 1;
        memcpy(value, default_value, n);
        value[n] = '\0';
        return (int)n;
    }
    value[0] = '\0';
    return 0;
}

void atrace_init(void) {}
uint64_t atrace_get_enabled_tags(void) { return 0; }
void atrace_begin_body(const char *name) { (void)name; }
void atrace_end_body(void) {}
