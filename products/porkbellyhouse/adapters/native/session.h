#pragma once
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct PbhSession PbhSession;
PbhSession* pbh_open_v1(void);
// UTF-8 JSON. The bytes belong to the session until the next poll or close.
// Single owner thread. Returns zero on success.
int pbh_poll_v1(PbhSession*, const char** bytes, size_t* length);
int pbh_command_v1(PbhSession*, const char* data, size_t length);
void pbh_close_v1(PbhSession*);
#ifdef __cplusplus
}
#endif
