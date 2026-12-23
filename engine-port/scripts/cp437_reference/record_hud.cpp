// Records the head-up display. The *.inc files are the code of Game::Render that
// record_ui.sh cuts out, compiled here with the names it uses.

#include <cmath>

#include "render.h"
#include "game.h"
#include "hp_bar.h"
#include "minimap_renderer.h"
#include "network_ingest.h"
#include "sprite_registry.h"

#include "record_ui.h"

extern uint64_t a3dGetTime();
int RendererGetTermPerformanceHudVisible() { return 1; }
bool ObserveRenderEnabled() { return false; }
static bool RendererGetEnvironmentalAnimationEnabled(Renderer*) { return true; }
static uint32_t g_web_render_stage_code, g_web_render_status_bar_duration_us;

// Positions in the cases are already those of the cell.
static bool project(Renderer*, const float pos[3], int view[3])
{
    view[0] = (int)floorf(pos[0]);
    view[1] = (int)floorf(pos[1] + pos[2]);
    view[2] = 0;
    return true;
}
#define ProjectCoords project

#include "max_hp.inc"

static Server* connection(int lag_ms)
{
    static Server server_state;
    server_state.connection.lag.lag_ms = lag_ms;
    server_state.connection.max_clients = 32;
    server_state.authority.head = nullptr;
    return &server_state;
}

static Game* game()
{
    Game* g = (Game*)calloc(1, sizeof(Game));
    g->ui.bars_pos = 7;
    g->ui.show_buts = true;
    g->camera.zoom = 1;
    strcpy(g->player.name_cp437, "player");
    return g;
}

static void record_status()
{
    Recording out("status");
    for (auto [width, height] : SIZES)
        for (int lag : { -1, 0, 57, 12345 })
        {
            Grid grid(width, height);
            AnsiCell* ptr = grid.cells.data();
            Server* server = lag < 0 ? nullptr : connection(lag);
            int FPSx10 = 599 + 7 * lag;
#include "status.inc"
            }
            out.add(std::to_string(lag), grid);
        }
}

static void record_ping()
{
    Recording out("ping");
    for (auto [width, height] : SIZES)
        for (int lag : { 0, 99, 100, 199, 200, 1500 })
        {
            Grid grid(width, height);
            AnsiCell* ptr = grid.cells.data();
            Server* server = connection(lag);
            {
#include "ping.inc"
            out.add(std::to_string(lag), grid);
        }
}

static void record_players()
{
    Recording out("players");
    static const char* names[] = { "Ana", "sixteen letters!", "more than sixteen letters" };
    for (auto [width, height] : SIZES)
        for (int count : { 0, 3, 40 })
        {
            Grid grid(width, height);
            AnsiCell* ptr = grid.cells.data();
            Game* g = game();
            Human& player = g->player;
            UiState& ui = g->ui;
            Server* server = connection(57);
            std::vector<Human> others(count);
            for (int i = 0; i < count; i++)
            {
                strcpy(others[i].name_cp437, names[i % 3]);
                others[i].life_state = i % 2 ? LIFE_STATE::DEAD : LIFE_STATE::ALIVE;
                others[i].next = i + 1 < count ? &others[i + 1] : nullptr;
            }
            server->authority.head = count ? others.data() : nullptr;
            {{
#include "players.inc"
            ;
            out.add(std::to_string(count), grid);
            free(g);
        }
}

static void record_names()
{
    Recording out("names");
    Sprite* sprite = load_sprite("player-0000.xp");
    for (auto [width, height] : SIZES)
        for (int i = 0; i < 8; i++)
        {
            Grid grid(width, height);
            AnsiCell* ptr = grid.cells.data();
            Game* g = game();
            Human& player = g->player;
            Human* remote = (Human*)calloc(1, sizeof(Human));
            strcpy(remote->name_cp437, "Friend \x01");
            Server* server = connection(0);
            DebugTelemetryState& debug = g->debug;
            Human* draw_h = i % 2 ? remote : &player;
            draw_h->sprite = i < 4 ? sprite : nullptr;
            const int view[2] = { (int[]){ width / 2, 3, width - 2, width / 3 }[i / 2],
                (int[]){ height / 2, 20, height + 3, 0 }[i / 2] };
#include "name.inc"
            out.add(std::to_string(i), grid);
            free(remote);
            free(g);
        }
}

DamageFloater damage_floaters[MAX_DAMAGE_FLOATERS];

static void record_damage()
{
    Recording out("damage");
    Renderer* renderer = nullptr;
    for (auto [width, height] : SIZES)
        for (int age : { 0, 499'999, 500'000, 699'999, 700'000, 999'999, 1'000'000 })
        {
            Grid grid(width, height);
            AnsiCell* ptr = grid.cells.data();
            const float edge = (float)width;
            const DamageFloater hits[4] = {
                { { 10, 12, 3 }, 7, 5'000'000, true },
                { { edge - 1, 9, 0 }, 250, 5'000'000, true },
                { { 0, 5, 0.5f }, 31, 5'000'000, true },
                { { 20, (float)height - 1, 0 }, 1, 5'000'000, true },
            };
            for (int i = 0; i < 4; i++) damage_floaters[i] = hits[i];
            uint64_t stamp = 5'000'000 + age;
            {
#include "damage.inc"
            out.add(std::to_string(age), grid);
        }
}

static void record_bars()
{
    Recording out("bars");
    Sprite* button = load_sprite("character.xp");
    for (auto [width, height] : SIZES)
        for (int bars_pos : { 7, 3, 0 })
            for (int hp : { -5, 0, 1, 9, 10, 33, 50, 99, 100, 120 })
            {
                Grid grid(width, height);
                AnsiCell* ptr = grid.cells.data();
                Game* g = game();
                UiState& ui = g->ui;
                CameraState& camera = g->camera;
                DebugTelemetryState& debug = g->debug;
                ui.bars_pos = bars_pos;
                camera.zoom = 1.25f;
                debug.dbg_self_hp = hp;
                debug.dbg_self_max_hp = hp == 50 ? 0 : 100;
                SpriteRegistry::character_button = button;
                PhysicsIO io = {};
                io.yaw = -44.96f;
                const float local_display_pos[3] = { 1234.55f, -0.04f, 377.25f * hp };
                const float local_display_dir = 271.05f;
                {
#include "bars.inc"
                }
                out.add(std::to_string(bars_pos) + "_" + std::to_string(hp), grid);
                free(g);
            }
}

void AsciickerProductInstallV1() {}

void record_hud()
{
    record_status();
    record_ping();
    record_players();
    record_names();
    record_damage();
    record_bars();
}
