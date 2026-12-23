// Records what the C++ CP437 runtime does, for the tests that compare the port with it.
// Run by record.sh, which also builds it against the sources of the runtime.
//
// Usage: record MAP PORT_DIR SCRATCH_DIR (from the root of the runtime's repository)

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <functional>
#include <iterator>
#include <set>
#include <sstream>
#include <string>
#include <vector>

#include "terrain.h"
#include "world.h"
#include "render.h"
#include "sprite.h"
#include "sprite_registry.h"
#include "enemygen.h"
#include "inventory.h"
#include "a3d_load_context.h"
#include "render_internal.h"
#include "physics.h"

// ---- What the engine expects from the rest of the game ----

static const uint64_t START_US = 1000000;
static uint64_t now = START_US;
uint64_t a3dGetTime() { return now; }

Terrain* terrain = nullptr;
World* world = nullptr;
char base_path[1024] = "./";
Material mat[256];
void* GetMaterialArr() { return mat; }
Sprite* keyb_sprite[5] = {};
Sprite* caps_sprite[3] = {};
void LoadGamePad() {}
void FreeGamePad() {}
int LoadMainMenuSprites(const char*) { return 0; }
void FreeMainMenuSprites() {}
Item* CreateItem() { return (Item*)calloc(1, sizeof(Item)); }
void DestroyItem(Item* item) { free(item); }
void AudioWalk(int, int, int, int) {}
void AudioJump(int, int) {}
#ifdef _WIN32
extern "C" int no_printf_count(int) { return 0; }
extern "C" { int (*__imp__set_printf_count_output)(int) = no_printf_count; }
#endif

// ---- Helpers ----

static const float WATER_LEVEL = 55;

[[noreturn]] static void fail(const std::string& message)
{
    fprintf(stderr, "record: %s\n", message.c_str());
    exit(1);
}

static std::ofstream create(const std::string& path)
{
    std::ofstream file(path, std::ios::binary);
    if (!file) fail("cannot write " + path);
    return file;
}

static void for_each_row(const std::string& path, const std::function<void(std::istringstream&)>& use)
{
    std::ifstream file(path);
    if (!file) fail("cannot read " + path);
    for (std::string line; std::getline(file, line);)
        if (!line.empty() && line[0] != '#')
        {
            std::istringstream row(line);
            use(row);
            if (!row) fail("bad line in " + path + ": " + line);
        }
}

// Rounded and without trailing zeros.
static std::string number(double value, int decimals)
{
    char text[64];
    snprintf(text, sizeof text, "%.*f", decimals, value);
    std::string s = text;
    s.erase(s.find_last_not_of('0') + 1);
    if (s.back() == '.') s.pop_back();
    return s == "-0" ? "0" : s;
}

static uint32_t fnv1a(uint32_t hash, const void* data, size_t size)
{
    for (size_t i = 0; i < size; i++)
        hash = (hash ^ ((const uint8_t*)data)[i]) * 16777619u;
    return hash;
}
static const uint32_t FNV_START = 2166136261u;

static float ground_at(float x, float y)
{
    double from[3] = { x, y, 1e6 }, down[3] = { 0, 0, -1 }, hit[3];
    if (!HitTerrain(terrain, from, down, hit, nullptr)) fail("a start is not on the terrain");
    return (float)hit[2];
}

static Sprite* load_sprite(const std::string& file, const std::string& name)
{
    Sprite* sprite = LoadSprite(("assets/sprites/" + file).c_str(), name.c_str());
    if (!sprite) fail("cannot load sprite " + file);
    return sprite;
}

// ---- The map ----

// Copy the map to `copy` without its items, which need the inventory of the game and are
// not drawn. Returns the names of its sprites.
static std::set<std::string> copy_without_items(const std::string& map, const std::string& copy)
{
    std::ifstream file(map, std::ios::binary);
    std::string in((std::istreambuf_iterator<char>(file)), std::istreambuf_iterator<char>());
    if (in.size() < 16) fail("cannot read " + map);
    size_t at = 8;
    auto read = [&] {
        int32_t value;
        if (at + 4 > in.size()) fail("the map ends early");
        memcpy(&value, &in[at], 4);
        at += 4;
        return value;
    };

    const int patches = read();
    at = 16 + (size_t)patches * 188 + 256 * sizeof(MatCell) * 64;
    const size_t world_start = at;
    int version = read(), count = version;
    if (version < 0) { version = -version; count = read(); }
    else version = 0;

    std::set<std::string> sprites;
    std::string kept;
    int kept_count = 0;
    const int story = version > 0 ? 4 : 0;
    for (int i = 0; i < count; i++)
    {
        const size_t start = at;
        const int kind = read();
        if (kind == -2) // item
        {
            at += (version >= 3 ? 16 : 8) + 16 + 4 + story;
            continue;
        }
        if (kind >= 0) // mesh with a name of this length
        {
            at += kind;
            const int length = read();
            at += length + 128 + 4 + story;
        }
        else // sprite
        {
            const int length = read();
            sprites.insert(in.substr(at, length));
            at += length + 12 + 4 + 4 + 4 + 16 + 4 + story;
        }
        if (at > in.size()) fail("the map ends early");
        kept += in.substr(start, at - start);
        kept_count++;
    }
    const int32_t header[2] = { -version, kept_count };
    auto out = create(copy);
    out.write(in.data(), world_start);
    out.write((const char*)header, sizeof header);
    out << kept << in.substr(at);
    return sprites;
}

static void load_map(const std::string& map, const std::string& scratch, PatchIndex** patches)
{
    const std::string copy = scratch + "/map.a3d";
    for (const std::string& name : copy_without_items(map, copy)) load_sprite(name, name);

    FILE* file = fopen(copy.c_str(), "rb");
    terrain = LoadTerrain(file, patches);
    for (Material& m : mat)
        if (fread(m.shade, sizeof(MatCell), 64, file) != 64) fail("no materials");
    world = LoadWorldRuntime(file);
    fclose(file);
    if (!terrain || !world) fail("cannot load the map");

    for (Mesh* mesh = GetFirstMesh(world); mesh; mesh = GetNextMesh(mesh))
    {
        char name[256], path[4096];
        GetMeshName(mesh, name, sizeof name);
        ResolveMeshAssetPath(path, sizeof path, base_path, name);
        if (!UpdateMesh(mesh, path)) fail(std::string("cannot load mesh ") + path);
    }
    RebuildWorld(world, true);
    float light[4] = { 1, 0, 1, .5f };
    UpdateTerrainDark(terrain, world, light, false);
}

// ---- Recordings ----

// Coordinates and shadow bits of every patch.
static void record_shadows(const PatchIndex* index, const std::string& path)
{
    std::vector<PatchIndex> patches(index, index + GetTerrainPatches(terrain));
    std::sort(patches.begin(), patches.end(), [](const PatchIndex& a, const PatchIndex& b) {
        return a.y != b.y ? a.y < b.y : a.x < b.x;
    });
    auto out = create(path);
    for (const PatchIndex& patch : patches)
    {
        const int32_t at[2] = { patch.x, patch.y };
        const uint64_t dark = GetTerrainDark(patch.patch);
        out.write((const char*)at, sizeof at);
        out.write((const char*)&dark, sizeof dark);
    }
}

static void record_movements(const std::string& dir)
{
    auto out = create(dir + "/trace.txt");
    out << "# What the runtime does: name step x y z speed_x speed_y speed_z facing walk_counter grounded\n";
    for_each_row(dir + "/moves.txt", [&](std::istringstream& row) {
        std::string name, script;
        int mount;
        float x, y;
        row >> name >> mount >> x >> y >> script;
        if (!row) return;

        uint64_t time = START_US;
        float start[3] = { x, y, ground_at(x, y) };
        Physics* physics = CreatePhysics(terrain, world, start, 0, 0, time, PHYSICS_CREATE_EXACT_POS);
        PhysicsIO io;
        memset(&io, 0, sizeof io);
        io.water = WATER_LEVEL;
        LocalPhysicsActorProfile actor;
        actor.kind = (LocalPhysicsActorProfile::Kind)mount;

        int step = 0;
        std::istringstream parts(script);
        for (std::string part; std::getline(parts, part, ',');)
        {
            int steps, jump;
            if (sscanf(part.c_str(), "%d:%f:%f:%d", &steps, &io.x_force, &io.y_force, &jump) != 4)
                fail("bad movement " + part);
            for (int i = 0; i < steps; i++)
            {
                io.jump = jump && i == 0;
                Animate(physics, time += 15000, &io, &actor, false);
                if (++step != 1 && step % 5 != 0) continue;
                float pos[3], speed[3];
                GetPhysicsPos(physics, pos);
                GetPhysicsVel(physics, speed);
                out << name << ' ' << step;
                for (float v : pos) out << ' ' << number(v, 4);
                for (float v : speed) out << ' ' << number(v, 4);
                out << ' ' << number(io.player_dir, 2) << ' ' << io.player_stp << ' ' << (int)io.grounded << '\n';
            }
        }
        DeletePhysics(physics);
    });
}

static void add_actors(const std::string& path)
{
    for_each_row(path, [](std::istringstream& row) {
        std::string name;
        float pos[3], yaw;
        int anim, frame, reps[4] = {};
        row >> name >> pos[0] >> pos[1] >> pos[2] >> yaw >> anim >> frame;
        if (row)
            CreateInst(world, load_sprite(name, name), INST_VISIBLE | INST_USE_TREE, pos, yaw, anim,
                       frame, reps, name.c_str(), -1);
    });
    RebuildWorld(world, true);
}

// Glyph, foreground and background of every cell of the views with or without actors.
static void record_frames(const std::string& dir, const std::string& scratch, bool with_actors)
{
    const int WIDTH = 240, HEIGHT = 135;
    for_each_row(dir + "/views.txt", [&](std::istringstream& row) {
        std::string name;
        float x, y, yaw;
        int perspective, last_frame, has_actors;
        row >> name >> x >> y >> yaw >> perspective >> last_frame >> has_actors;
        if (!row || (bool)has_actors != with_actors) return;

        float pos[3] = { x, y, ground_at(x, y) }, light[4] = { .5f, 0, .5f, .5f };
        int shift[2] = { 0, 0 };
        std::vector<AnsiCell> cells(WIDTH * HEIGHT);
        now = START_US;
        Renderer* renderer = CreateRenderer(now);
        for (int frame = 0; frame <= last_frame; frame++)
        {
            now = START_US + frame * 16666ull;
            Render(renderer, now, terrain, world, WATER_LEVEL, 1.f, yaw, pos, light, WIDTH, HEIGHT,
                   cells.data(), nullptr, shift, perspective != 0, nullptr, nullptr);
        }
        auto out = create(scratch + "/" + name + ".cells");
        for (const AnsiCell& cell : cells) out.put(cell.gl).put(cell.fg).put(cell.bk);
    });
}

static void record_atlases(const std::string& sprites, const std::string& path)
{
    std::vector<std::string> names;
    for (const auto& file : std::filesystem::directory_iterator(sprites))
    {
        // Only those named after equipment, such as player-0110.
        const std::string name = file.path().stem().string();
        const size_t dash = name.rfind('-');
        if (dash != std::string::npos && name.find_first_not_of("0123456789", dash + 1) == std::string::npos)
            names.push_back(name);
    }
    std::sort(names.begin(), names.end());

    auto out = create(path);
    out << "# Sprite atlases as loaded by the C++ CP437 runtime:\n"
           "# name projections angles animation-lengths frame-size anchor reflected-anchor hash-of-cells\n";
    for (const std::string& name : names)
    {
        const Sprite* sprite = load_sprite(name + ".xp", name + " atlas");
        out << name << ' ' << sprite->projs << ' ' << sprite->angles << ' ';
        for (int i = 0; i < sprite->anims; i++) out << (i ? "," : "") << sprite->anim[i].length;
        uint32_t hash = FNV_START;
        for (int i = 0; i < sprite->frames; i++)
        {
            const Sprite::Frame& frame = sprite->atlas[i];
            uint32_t frame_hash = FNV_START;
            for (int c = 0; c < frame.width * frame.height; c++)
            {
                const AnsiCell& cell = frame.cell[c];
                const uint8_t bytes[4] = { cell.fg, cell.bk, cell.gl, cell.spare };
                frame_hash = fnv1a(frame_hash, bytes, sizeof bytes);
            }
            hash = fnv1a(hash, &frame_hash, sizeof frame_hash);
        }
        out << ' ' << sprite->atlas[0].width << 'x' << sprite->atlas[0].height;
        for (int i : { 0, sprite->frames - 1 })
        {
            const int* anchor = sprite->atlas[i].ref;
            out << ' ' << anchor[0] << ',' << anchor[1] << ',' << anchor[2];
        }
        char text[16];
        snprintf(text, sizeof text, " %08x\n", hash);
        out << text;
    }
}

int main(int argc, char** argv)
{
    if (argc != 4) fail("usage: record MAP PORT_DIR SCRATCH_DIR");
    const std::string port = argv[2], scratch = argv[3], golden = port + "/tests/golden";
    const std::string meshes = "ASCIICKER_ACTIVE_MESH_ROOT=" + port + "/assets/meshes";
    putenv(strdup(meshes.c_str()));

    PatchIndex* patches = nullptr;
    load_map(argv[1], scratch, &patches);
    record_shadows(patches, scratch + "/shadows.bin");
    record_movements(golden + "/cp437_movement");
    record_frames(golden + "/cp437_frames", scratch, false);
    add_actors(golden + "/cp437_frames/actors.txt");
    record_frames(golden + "/cp437_frames", scratch, true);
    record_atlases(port + "/assets/sprites", golden + "/sprite_atlases.txt");
    return 0;
}
