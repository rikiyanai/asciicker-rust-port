// Neither the server nor the client makes sounds.
#include "audio.h"
void AudioWalk(int, int, int, int) {}
void AudioJump(int, int) {}
void AudioAttack(int, int, int) {}
void AudioHurt(int, int) {}
void AudioDie(int, int) {}
void AudioMute(bool) {}
int AudioSpatialVolume(int, float) { return 0; }

// Asked for by sprite_registry.cpp, but not in every C runtime.
extern "C"
{
	static int no_printf_count(int) { return 0; }
	int (*__imp__set_printf_count_output)(int) = no_printf_count;
}
