// Prints cells as the terminal version of the runtime does. `print_excerpt.inc` holds the
// font table and `Print` of game_app.cpp, which itself needs all of the game to compile.
//
// Usage: record_terminal CELLS WIDTH console|xterm > BYTES
//   CELLS  glyph, foreground and background of each cell, the lowest row first

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>

#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#define write _write
#define STDOUT_FILENO 1
#else
#include <unistd.h>
#endif

struct AnsiCell { uint8_t fg, bk, gl, spare; };
int tty = -1;

#include "print_excerpt.inc"

int main(int argc, char** argv)
{
	if (argc != 4)
		return 2;
#ifdef _WIN32
	_setmode(STDOUT_FILENO, _O_BINARY);
#endif
	std::vector<AnsiCell> cells;
	FILE* file = fopen(argv[1], "rb");
	uint8_t cell[3];
	while (file && fread(cell, 1, 3, file) == 3)
		cells.push_back({ cell[1], cell[2], cell[0], 0xFF });
	int width = atoi(argv[2]);
	if (strcmp(argv[3], "console") == 0)
		tty = 1;

	char utf[256][4];
	for (int i = 0; i < 256; i++)
		utf[i][CP437[i](utf[i])] = 0;
	Print(cells.data(), width, (int)cells.size() / width, utf);
}
