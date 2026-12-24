// The game of the C++ runtime as a client without a window: everything of game_app.cpp up to its
// main(), which needs V8, and this main() instead. It plays by keys from standard input and tells
// what it knows on standard output.
//
//   client.exe ADDRESS PORT USER SKIN MAP.a3d
//
// Input:  down KEY | up KEY | type TEXT | quit
// Output: 10 times a second, lines that begin with "@":
//   @me ID TICK LIFE HP X Y Z
//   @player ID LIFE X Y Z SKIN NAME
//   @npc ID LIFE HP X Y Z
//   @item ID DEFINITION OWNER FLAGS X Y Z
//   @said ID TEXT
//   @end
#include "game_app_part.inc"

#include <deque>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

// What the window and the scripts would bring.
uint64_t a3dGetTime()
{
	LARGE_INTEGER count, per_second;
	QueryPerformanceCounter(&count);
	QueryPerformanceFrequency(&per_second);
	return count.QuadPart / per_second.QuadPart * 1000000 +
		count.QuadPart % per_second.QuadPart * 1000000 / per_second.QuadPart;
}
void SetMouseLook(Game*, bool) {}
void exit_handler(int) { _exit(5); }
void akAPI_Exec(const char*, int, bool) {}
bool akAPI_OnSay(const char*, int, bool*) { return false; }
bool akAPI_OnFrame() { return false; }

static std::mutex lines_lock;
static std::deque<std::string> lines;

static void ReadLines()
{
	char line[512];
	while (fgets(line, sizeof(line), stdin))
	{
		line[strcspn(line, "\r\n")] = 0;
		std::lock_guard<std::mutex> guard(lines_lock);
		lines.push_back(line);
	}
	std::lock_guard<std::mutex> guard(lines_lock);
	lines.push_back("quit");
}

static int Key(const std::string& name)
{
	if (name.size() == 1 && name[0] >= 'a' && name[0] <= 'z')
		return A3D_A + (name[0] - 'a');
	if (name.size() == 1 && name[0] >= '0' && name[0] <= '9')
		return A3D_0 + (name[0] - '0');
	if (name == "space") return A3D_SPACE;
	if (name == "tab") return A3D_TAB;
	if (name == "enter") return A3D_ENTER;
	fprintf(stderr, "unknown key %s\n", name.c_str());
	exit(3);
}

/// False at the end. A window sends characters as well as keys.
static bool Command(const std::string& line)
{
	const size_t space = line.find(' ');
	const std::string verb = line.substr(0, space);
	const std::string rest = space == std::string::npos ? "" : line.substr(space + 1);
	if (verb == "down")
	{
		game->OnKeyb(KEYB_DOWN, Key(rest));
		if (rest.size() == 1)
			game->OnKeyb(KEYB_CHAR, rest[0]);
		else if (rest == "enter")
			game->OnKeyb(KEYB_CHAR, '\n');
		else if (rest == "space")
			game->OnKeyb(KEYB_CHAR, ' ');
	}
	else if (verb == "up")
		game->OnKeyb(KEYB_UP, Key(rest));
	else if (verb == "type")
		for (char character : rest)
			game->OnKeyb(KEYB_CHAR, character);
	return verb != "quit";
}

static void Report()
{
	const LocalPlayerState& me = game->player;
	ServerAuthority& known = server->authority;
	// The bar shows this health. `me.HP` only changes with a new life.
	printf("@me %d %u %d %d %.3f %.3f %.3f\n", server->connection.local_id,
		(unsigned)known.snapshot_client.last_snapshot_tick, game->ui.main_menu ? 0 : (int)me.life_state,
		(int)game->debug.dbg_self_hp, me.pos[0], me.pos[1], me.pos[2]);
	for (Human* h = known.head; h; h = (Human*)h->next)
	{
		const int id = (int)(h - known.others);
		printf("@player %d %d %.3f %.3f %.3f %u %s\n", id, (int)h->life_state, h->pos[0], h->pos[1],
			h->pos[2], (unsigned)h->appearance_v2.skin_definition_id, h->name);
		static uint64_t told[256];
		for (int i = 0; i < h->talks; i++)
			if (h->talk[i].stamp > told[id])
			{
				told[id] = h->talk[i].stamp;
				printf("@said %d %s\n", id, h->talk[i].box->buf);
			}
	}
	for (int i = 0; i < known.npc_repo.npc_count; i++)
	{
		const auto& npc = known.npc_repo.npcs[i];
		printf("@npc %u %d %d %.3f %.3f %.3f\n", (unsigned)npc.entity_id, (int)npc.life_state,
			(int)npc.hp, npc.pos[0], npc.pos[1], npc.pos[2]);
	}
	for (const auto& item : known.auth_item.items)
		if (item.valid)
			printf("@item %u %u %u %u %.3f %.3f %.3f\n", (unsigned)item.item_id,
				(unsigned)item.item_definition_id, (unsigned)item.owner_id, (unsigned)item.v2_state_flags,
				item.pos[0], item.pos[1], item.pos[2]);
	printf("@end\n");
	fflush(stdout);
}

int main(int argc, char* argv[])
{
	if (argc != 6)
		return 3;
	// The settings of the user stay as they are.
	strcpy(conf_path, "./asciicker.cfg");
	strcpy(base_path, "./");
	strcpy(g_requested_a3d_path, argv[5]);
	SetRequestedJoinSkin(argv[4], "argument");
	MakeStamp = a3dGetTime;
	// The menu starts the game by itself when there is this file.
	_mkdir(".run");
	fclose(fopen(".run/auto-shot-on-first-frame.flag", "wb"));

	GameServer* connected = Connect(argv[1], argv[2], "ws/y8/", argv[3]);
	if (!connected)
	{
		printf("@refused\n");
		return 2;
	}
	strcpy(player_name, argv[3]);
	ConvertToCP437(player_name_cp437, player_name, (int)sizeof(player_name_cp437));
	LoadSprites();
	server = connected;
	if (!connected->Start())
		return 4;
	game = CreateGame();
	const int width = 120, height = 70;
	game->OnSize(width, height, 8, 8);
	std::vector<AnsiCell> cells(width * height);
	std::thread(ReadLines).detach();

	uint64_t next_report = 0;
	while (server)
	{
		for (;;)
		{
			std::string line;
			{
				std::lock_guard<std::mutex> guard(lines_lock);
				if (lines.empty())
					break;
				line = lines.front();
				lines.pop_front();
			}
			if (!Command(line))
			{
				StopGameServerClientConnection();
				printf("@left\n");
				fflush(stdout);
				_exit(0);
			}
		}
		server->Proc();
		if (!server)
			break;
		const uint64_t now = MakeStamp();
		game->Render(now, cells.data(), width, height);
		// Root goes back to its menu when the first snapshot comes after the map; numabe goes on.
		if (server && game->ui.main_menu && game->physics &&
			LocalPlayerAuthoritativePoseReady(game->player, true))
			game->OnKeyb(KEYB_CHAR, '\n');
		if (server && now >= next_report)
		{
			next_report = now + 100000;
			Report();
		}
		THREAD_SLEEP(8);
	}
	printf("@lost\n");
	fflush(stdout);
	_exit(1);
}
