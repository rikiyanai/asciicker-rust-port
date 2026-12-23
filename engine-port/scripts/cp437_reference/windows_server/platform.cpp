// The server ends as after SIGTERM when its standard input is closed, so none outlives the program
// that started it.
#include "shim.h"

extern volatile bool isRunning;

static DWORD WINAPI wait_for_end(void*)
{
	char byte;
	DWORD size;
	while (ReadFile(GetStdHandle(STD_INPUT_HANDLE), &byte, 1, &size, 0) && size)
	{
	}
	isRunning = false;
	return 0;
}

static const HANDLE thread = CreateThread(0, 0, wait_for_end, 0, 0, 0);

// A server is silent.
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
