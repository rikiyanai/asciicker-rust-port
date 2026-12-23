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
