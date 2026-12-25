// Plays scenes on the authoritative server of the C++ runtime (numabe) and writes down what goes in and
// what comes out, for tests/replay.rs of the crate asciicker-sim.
//
// Usage: record_server OUTPUT_DIR MAP, in the folder numabe of the runtime. See record_server.sh.
// Scenes whose names begin with map_ take place on the MAP, all others on level ground.
//
// A recording is a list of entries: kind (1 byte), player (1 byte), length (2 bytes), data.
// What the world is made of, first of all:
//   'H' height of level ground (float)
//   'G' enemy generator (44 bytes as in the map file)
//   'I' item on the map: definition, style (uint16), position (3 floats), story id (int32)
//   'P' player start: position, yaw, direction (5 floats)
//   'Z' seed of the random numbers (uint32); the world is set up here
//   'B' swords break blocks from here on
// What happens:
//   'C' connect  'D' disconnect  'M' message with the time of arrival (uint64, microseconds) before it
//   'A' the player gets profile 200, which nobody can ask for in C++
//   'T' one tick; then follow 'O' the messages that the server sends to a player in this tick
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <stdlib.h>
#include <functional>
#include <string>
#include <vector>

#include "engine/rapture_standoff.h"
#include "engine/world.h"
#include "engine/terrain.h"
#include "engine/enemygen.h"
#include "engine/sprite_registry.h"
#include "engine/inventory.h"

static uint32_t random_state;
static int scene_rand()
{
    random_state = random_state * 1103515245u + 12345u;
    return (int)((random_state >> 16) & 0x7FFF);
}

struct SceneItem { uint16_t definition, style; float pos[3]; int32_t story_id; };
static std::vector<SceneItem> scene_items;
static void SceneQueryWorldItems(World*, WorldItemInstCB cb, void* cookie)
{
    for (SceneItem& it : scene_items)
    {
        static Item* item = (Item*)calloc(1, sizeof(Item));
        item->item_definition_id = it.definition;
        item->visual_style_id = it.style;
        cb(0, item, it.pos, 0, it.story_id, cookie);
    }
}

// What the chase and the follow code should do, see record_server.sh.
static void PushAhead(float dx, float dy, float inv, float force[2])
{
    const float r = (float)(RaptureFacingDegFromWorld(dx, dy) * (M_PI / 180.0));
    const float x = dx * inv, y = dy * inv;
    force[0] = x * cosf(r) + y * sinf(r);
    force[1] = -x * sinf(r) + y * cosf(r);
}

static bool scene_breaks_blocks;

// A server has one world and loads the mesh of the blocks once. Here every scene has a world.
template <class State> static void ForgetInOtherWorld(const State* state, Mesh*& mesh, bool& tried)
{
    static const World* known = 0;
    if (!state || state->world == known) return;
    known = state->world;
    mesh = 0;
    tried = false;
}

#define rand scene_rand
#define QueryWorldItems SceneQueryWorldItems
#include "server_rules.inc"
#undef rand

// The part of server_tick.cpp behind this needs POSIX sockets. The rules use these few functions of it.
static std::function<void(uint8_t, const void*, size_t)> on_reject;
static void SvrWakeIOThread(ServerState*) {}
static inline void ip_rate_lock(ServerState*) {}
static inline void ip_rate_unlock(ServerState*) {}
static void ip_rate_dec(ServerState*, uint32_t) {}
static void IOSendJoinRejectV2(const ServerState*, TCP_SOCKET, uint8_t) {}

char base_path[1024] = "./";
int max_players = 50;
volatile bool isRunning = true;
EnemyGen* enemygen_head = 0;
EnemyGen* enemygen_tail = 0;
Sprite* keyb_sprite[5] = {};
Sprite* caps_sprite[3] = {};
void LoadGamePad() {}
void FreeGamePad() {}
Item* CreateItem() { return (Item*)calloc(1, sizeof(Item)); }
void DestroyItem(Item* item) { free(item); }
void AudioWalk(int, int, int, int) {}
void AudioJump(int, int) {}
int RenderS3Active(const Renderer*) { return 0; }
int RenderS3DepthOrientationParity(float) { return 0; }
extern "C" int no_printf_count(int) { return 0; }
extern "C" { int (*__imp__set_printf_count_output)(int) = no_printf_count; }
void THREAD_SLEEP(int) {}
bool THREAD_CREATE_DETACHED(void* (*)(void*), void*) { return false; }
MUTEX_HANDLE* MUTEX_CREATE() { return 0; }
void MUTEX_LOCK(MUTEX_HANDLE*) {}
void MUTEX_UNLOCK(MUTEX_HANDLE*) {}
unsigned int INTERLOCKED_INC(volatile unsigned int* p) { return ++*p; }
// As in mp_move.cpp, which needs the whole client.
uint8_t MpMoveFlagsMount(uint8_t flags) { return (flags & 0x18) >> 3; }
int WS_WRITE(TCP_SOCKET, const uint8_t*, int, int, int) { return 0; }

// Waves come from the clock; they are the same again after this time, as if it had started at 0.
const uint64_t WAVE_PERIOD_US = 2048 << 10;
static uint64_t now_us;
uint64_t a3dGetTime() { return now_us; }

[[noreturn]] static void fail(const std::string& what)
{
    fprintf(stderr, "record_server: %s\n", what.c_str());
    exit(1);
}

static const char* output_dir;
static const char* map_path;

#include "copy_without_items.h"

static void load_map(Terrain** terrain, World** world)
{
    const std::string copy = std::string(output_dir) + "/map.a3d";
    copy_without_items(map_path, copy);
    FILE* file = fopen(copy.c_str(), "rb");
    *terrain = LoadTerrain(file);
    fseek(file, 256 * sizeof(MatCell) * 4 * 16, SEEK_CUR);
    *world = LoadWorldRuntime(file);
    fclose(file);
    if (!*terrain || !*world) fail(std::string("cannot load the map: ") + WorldLoadRejectReason());
    for (Mesh* mesh = GetFirstMesh(*world); mesh; mesh = GetNextMesh(mesh))
    {
        char name[256], path[4096];
        GetMeshName(mesh, name, sizeof name);
        ResolveMeshAssetPath(path, sizeof path, base_path, name);
        if (!UpdateMesh(mesh, path)) fail(std::string("cannot load mesh ") + path);
    }
    RebuildWorld(*world, true);
}

struct Scene
{
    FILE* file;
    ServerState* state;
    Terrain* terrain = 0;
    World* world = 0;
    std::vector<EnemyGen> generators;
    float height;
    uint16_t seq[SVR_MAX_CLIENTS] = {};
    uint16_t last_snapshot[SVR_MAX_CLIENTS] = {};
    bool acks[SVR_MAX_CLIENTS] = {};
    uint32_t script_random = 7;

    void entry(char kind, int player, const void* data, size_t size)
    {
        uint8_t head[4] = { (uint8_t)kind, (uint8_t)player, (uint8_t)size, (uint8_t)(size >> 8) };
        if (size > 0xFFFF) fail("entry too long");
        fwrite(head, 1, 4, file);
        fwrite(data, 1, size, file);
    }

    explicit Scene(const char* name, float ground = 100)
    {
        const std::string path = std::string(output_dir) + "/" + name + ".scene";
        file = fopen(path.c_str(), "wb");
        if (!file) fail("cannot write " + path);
        height = ground;
        if (strncmp(name, "map_", 4) == 0) load_map(&terrain, &world);
        entry('H', 0, &height, 4);
        scene_items.clear();
        scene_breaks_blocks = false;
        enemygen_head = 0;
    }

    float ground_at(float x, float y) const
    {
        if (!terrain) return height;
        double from[3] = { x, y, 1e6 }, down[3] = { 0, 0, -1 }, hit[3];
        if (!HitTerrain(terrain, from, down, hit, nullptr)) fail("a place is not on the map");
        return (float)hit[2];
    }

    void item(uint16_t definition, float x, float y, int32_t story_id = -1, uint16_t style = 0)
    {
        SceneItem it = { definition, style, { x, y, 0 }, story_id };
        scene_items.push_back(it);
        uint8_t data[20];
        memcpy(data, &definition, 2);
        memcpy(data + 2, &style, 2);
        memcpy(data + 4, it.pos, 12);
        memcpy(data + 16, &story_id, 4);
        entry('I', 0, data, sizeof data);
    }

    void enemies(float x, float y, int count, int revive_min, int revive_max,
                 int armor, int helmet, int sword, int crossbow)
    {
        EnemyGen g = {};
        g.pos[0] = x; g.pos[1] = y; g.pos[2] = ground_at(x, y);
        g.alive_max = count; g.revive_min = revive_min; g.revive_max = revive_max;
        g.armor = armor; g.helmet = helmet; g.sword = sword; g.crossbow = crossbow;
        generators.push_back(g);
        entry('G', 0, g.pos, 44);
    }

    void start(float x, float y, uint32_t seed)
    {
        if (!terrain)
        {
            world = CreateWorld();
            terrain = CreateTerrain();
            for (int py = -40; py < 40; py++)
                for (int px = -40; px < 40; px++)
                    AddTerrainPatch(terrain, px, py, (int)height);
        }

        const float pose[5] = { x, y, ground_at(x, y), 45, 0 };
        entry('P', 0, pose, sizeof pose);
        WorldSetPlayerStart(world, pose, pose[3], pose[4]);
        for (size_t i = 0; i < generators.size(); i++)
        {
            generators[i].next = i + 1 < generators.size() ? &generators[i + 1] : 0;
            generators[i].prev = i ? &generators[i - 1] : 0;
        }
        enemygen_head = generators.empty() ? 0 : &generators[0];

        now_us = WAVE_PERIOD_US;
        random_state = seed;
        entry('Z', 0, &seed, 4);
        state = (ServerState*)calloc(1, sizeof(ServerState));
        SvrStateInit(state, terrain, world);
        char error[256] = {};
        if (!SvrLoadStartupAppearanceContract(state, error, sizeof error)) fail(error);
        ServerWorldEntityRegistryInit(&state->world_entities);
        SvrInitNpcs(state);
        SvrInitWorldItems(state);
        state->tick_stamp_us = now_us;
    }

    void push(int player, const void* data, size_t size)
    {
        ClientIO* cio = &state->clients[player];
        if (cio->in_write - cio->in_read >= SVR_MSG_RING_SIZE) return;
        ClientIO::InMsg* m = &cio->in_ring[cio->in_write & SVR_MSG_RING_MASK];
        memcpy(m->data, data, size);
        m->size = (uint16_t)size;
        m->recv_stamp_us = now_us;
        cio->in_write++;
    }

    void send(int player, const void* data, size_t size)
    {
        std::vector<uint8_t> logged(8 + size);
        memcpy(logged.data(), &now_us, 8);
        memcpy(logged.data() + 8, data, size);
        entry('M', player, logged.data(), logged.size());
        push(player, data, size);
    }

    void join(int player, const char* name, const char* skin, bool acks_snapshots = true)
    {
        ClientIO* cio = &state->clients[player];
        const uint8_t connect = SVR_SYNTHETIC_CONNECT;
        cio->phase = CPHASE_CONNECTING;
        push(player, &connect, 1);
        entry('C', player, 0, 0);
        acks[player] = acks_snapshots;
        seq[player] = 0;

        STRUCT_REQ_JOIN_V2 req = {};
        const SvrAppearanceContractState& c = state->appearance_contract;
        req.token = 'G';
        req.appearance_contract_version = c.contract_version;
        snprintf(req.bundle_hash, sizeof req.bundle_hash, "%s", c.bundle_hash);
        snprintf(req.ids_lock_hash, sizeof req.ids_lock_hash, "%s", c.ids_lock_hash);
        snprintf(req.glyph_manifest_hash, sizeof req.glyph_manifest_hash, "%s", c.glyph_manifest_hash);
        snprintf(req.content_pack_id, sizeof req.content_pack_id, "%s", c.content_pack_id);
        snprintf(req.lut_hash, sizeof req.lut_hash, "%s", c.lut_hash);
        snprintf(req.page_atlas_chain_hash, sizeof req.page_atlas_chain_hash, "%s", c.page_atlas_chain_hash);
        strncpy(req.name, name, 30);
        strncpy(req.requested_skin, skin, sizeof req.requested_skin);
        send(player, &req, sizeof req);
    }

    void leave(int player)
    {
        const uint8_t disconnect = SVR_SYNTHETIC_DISCONNECT;
        push(player, &disconnect, 1);
        entry('D', player, 0, 0);
    }

    void break_blocks()
    {
        scene_breaks_blocks = true;
        entry('B', 0, 0, 0);
    }

    // As SvrPrepareJoinName does with a chosen skin.
    void arm(int player)
    {
        entry('A', player, 0, 0);
        SvrActorVisualProfileCatalog cache = {};
        SvrLoadActorVisualProfileCatalog(&cache);
        const auto* profile = SvrFindAppearanceProfileById(&cache, 200);
        SvrApplyProfileToAppearance(&state->players[player].appearance, &cache, profile,
            SVR_APPEARANCE_SOURCE_SCENE_PROFILE, SVR_APPEARANCE_SUBJECT_SCENE_ROLE, profile->slug);
    }

    void move(int player, float fx, float fy, float yaw, uint8_t flags = 0)
    {
        STRUCT_REQ_INPUT_MOVE m = {};
        m.token = 'M';
        m.move_x = (int8_t)lroundf(fx * 127);
        m.move_y = (int8_t)lroundf(fy * 127);
        m.yaw100 = (int16_t)lroundf(yaw * 100);
        m.flags = flags;
        m.input_seq = ++seq[player];
        send(player, &m, sizeof m);
    }

    void swing(int player, int target = -1)
    {
        STRUCT_REQ_SWING s = {};
        s.token = target < 0 ? 'H' : 'X';
        s.target_id = target < 0 ? 0xFFFF : (uint16_t)target;
        send(player, &s, sizeof s);
    }

    void act(int player, uint8_t kind, uint16_t item_id)
    {
        STRUCT_REQ_ITEM_ACTION a = {};
        a.token = 'I';
        a.kind = kind;
        a.item_id = item_id;
        send(player, &a, sizeof a);
    }

    void talk(int player, const char* text)
    {
        std::vector<uint8_t> m(4 + strlen(text));
        m[0] = 'T';
        m[1] = (uint8_t)strlen(text);
        memcpy(m.data() + 4, text, strlen(text));
        send(player, m.data(), m.size());
    }

    void next_skin(int player)
    {
        STRUCT_REQ_SKIN_CYCLE s = {};
        s.token = 'S';
        send(player, &s, sizeof s);
    }

    void tick(int count = 1)
    {
        while (count--)
        {
            now_us += SVR_TICK_INTERVAL_US;
            state->tick++;
            state->tick_stamp_us += SVR_TICK_INTERVAL_US;
            ServerTick(state);
            entry('T', 0, &state->tick, 4);
            for (int i = 0; i < SVR_MAX_CLIENTS; i++)
                read_output(i);
        }
    }

    void read_output(int player)
    {
        ClientIO* cio = &state->clients[player];
        if (!cio->new_data) return;
        const int published = cio->shared_idx;
        ClientIO::OutBuf* ob = &cio->out[published];
        for (int at = 0; at < ob->len;)
        {
            size_t size = ob->data[at + 1] & 0x7F;
            at += 2;
            if (size == 126) { size = ob->data[at] << 8 | ob->data[at + 1]; at += 2; }
            else if (size == 127) fail("message longer than 65535");
            const uint8_t* message = ob->data + at;
            entry('O', player, message, size);
            if (message[0] == 'b' || message[0] == 'q')
                memcpy(&last_snapshot[player], message + offsetof(STRUCT_SNAPSHOT_BASELINE, seq), 2);
            at += (int)size;
        }
        ob->len = 0;
        cio->new_data = 0;
        if (acks[player])
        {
            STRUCT_REQ_SNAPSHOT_ACK a = {};
            a.token = 'A';
            a.seq = last_snapshot[player];
            send(player, &a, sizeof a);
        }
    }

    int random(int n)
    {
        script_random = script_random * 1664525u + 1013904223u;
        return (int)((script_random >> 12) % (uint32_t)n);
    }

    const SvrPlayerState& player(int i) const { return state->players[i]; }
    const SvrNpcState& npc(int i) const { return state->npcs[i]; }

    // View direction in which forward leads to this point.
    float yaw_to(int player, float x, float y) const
    {
        const SvrPlayerState& p = state->players[player];
        return (float)(atan2(y - p.pos[1], x - p.pos[0]) * 180 / M_PI) - 90;
    }

    ~Scene()
    {
        fclose(file);
        printf("%u ticks\n", (unsigned)state->tick);
        free(state);
    }
};

#include "record_server_scenes.inc"

int main(int argc, char** argv)
{
    if (argc != 3) fail("usage: record_server OUTPUT_DIR MAP");
    output_dir = argv[1];
    map_path = argv[2];
    // Sprites and meshes are beside the folder numabe, the profiles of the actors in it.
    strcpy(base_path, "../");
    LoadSprites();
    play_scenes();
}
