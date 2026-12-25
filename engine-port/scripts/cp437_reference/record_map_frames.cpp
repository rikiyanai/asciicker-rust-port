// Draws maps with the CP437 renderer, for tests/map_parity.rs. Built by
// record_map_frames.sh, once with each of the two engines.
//
// Usage: record VIEWS TRAINS OUT_DIR (from the root of the runtime's repository)
//
// Writes OUT_DIR/<view>.cells with glyph, foreground and background of every cell of a
// view, <view>.glyphs with cell and id of every glyph outside of code page 437 (only the
// engine in engine/), and prints the items of every map in the order in which the server finds them.
//
// The glyph profiles of the maps name an older version of the glyph manifest, so the engines
// refuse to load these maps. The recorder corrects the hash in a copy of the profile; the
// output marks these maps with "outdated".
//
// Usage: record shadows MAP OUT_FILE PART PARTS SECONDS, see record_shadows.sh
//        record shadows_without_items MAP OUT_FILE PART PARTS SECONDS, for maps whose items are
//        too old for the engines, which refuse them
//
// Adds the shadows of patches to OUT_FILE, as in <view>.shadows, until those of this part are
// done or the time is over. The next run goes on from there. The patches come in an order that
// spreads those of any run over the whole map.
//
// The shadows of the town of Numabe take the engines hours. A view with a number of patches
// has only the shadows of the patches up to there around it; <view>.shadows has these: x and
// y (int32) and the bits (uint64) of each. A view with a time of the timetable shows the cars
// that TRAINS (made by record_trains.sh) has for it. Nothing else is changed.

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iterator>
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
#include "material_glyph_plane.h"
#include "material_sidecar.h"
#include "render_internal.h"
#include "stubs.h"
#ifdef NUMABE
void RegisterMapSprites(const char* a3d_path);
#endif

static const uint64_t START_US = 1000000;
static const float WATER_LEVEL = 55;
static const int WIDTH = 240, HEIGHT = 135;
static std::string scratch;
static PatchIndex* patches;

[[noreturn]] static void fail(const std::string& message)
{
    fprintf(stderr, "record_map_frames: %s\n", message.c_str());
    exit(1);
}

static int apply_glyph(void* materials, int material, int elevation, int shade, GlyphId glyph, uint16_t coverage)
{
    Material& m = ((Material*)materials)[material];
    if (!m.glyph_plane) material_glyph_plane_init(m.glyph_plane = material_glyph_plane_alloc());
    m.glyph_plane->cells[elevation * 16 + shade] = glyph;
    m.glyph_plane->coverage[elevation * 16 + shade] = coverage;
    return 0;
}

// Returns whether the engine accepts the profile as it is.
static bool load_glyphs(const std::string& map, int* count)
{
    char error[512] = "";
    if (!material_sidecar_load_apply_for_map(map.c_str(), apply_glyph, mat, "", count, error, sizeof error))
        return true;
    const std::string message = error, computed = "computed ";
    const size_t at = message.find(computed);
    if (message.find("manifest hash mismatch") == std::string::npos || at == std::string::npos)
        fail("glyph profile of " + map + ": " + message);

    std::ifstream in(map + ".glyph_profile.json", std::ios::binary);
    std::string profile((std::istreambuf_iterator<char>(in)), std::istreambuf_iterator<char>());
    const std::string key = "\"glyph_manifest_hash\": \"";
    const size_t hash = profile.find(key);
    if (hash == std::string::npos) fail("no hash in the glyph profile of " + map);
    profile.replace(hash + key.size(), 64, message.substr(at + computed.size(), 64));
    const std::string copy = scratch + "/corrected";
    std::ofstream(copy + ".glyph_profile.json", std::ios::binary) << profile;
    if (material_sidecar_load_apply_for_map(copy.c_str(), apply_glyph, mat, "", count, error, sizeof error))
        fail("corrected glyph profile of " + map + ": " + error);
    std::filesystem::remove(copy + ".glyph_profile.json");
    return false;
}

#include "copy_without_items.h"

// What LoadGame (mainmenu.cpp) does.
static void load_map(const std::string& path, bool shade)
{
    using Clock = std::chrono::steady_clock;
    const Clock::time_point start = Clock::now();
    // A map can have a folder with its own meshes.
    const std::string meshes = std::filesystem::absolute(path).parent_path().string() + "/meshes";
    const std::string variable = "ASCIICKER_ACTIVE_MESH_ROOT=";
    putenv(strdup((std::filesystem::is_directory(meshes) ? variable + meshes : variable).c_str()));

    if (world) DeleteWorld(world);
    if (terrain) DeleteTerrain(terrain);
    FILE* file = fopen(path.c_str(), "rb");
    if (!file) fail("cannot read " + path);
    if (patches) FreePatchIndex(patches);
    terrain = LoadTerrain(file, &patches);
    if (!terrain) fail("no terrain in " + path);
    for (Material& m : mat)
    {
        if (fread(m.shade, sizeof(MatCell), 64, file) != 64) fail("no materials in " + path);
        material_glyph_plane_free(m.glyph_plane);
        m.glyph_plane = nullptr;
    }
    int glyphs = 0;
    const bool outdated = !load_glyphs(path, &glyphs);
    for (int r = 0; r < 4; r++)
        for (int s = 0; s < 16; s++)
        {
            const uint8_t level = (uint8_t)(255 * (1.0f - (s / 16.0f) * 0.15f));
            mat[250].shade[r][s] = { { level, level, level }, (uint8_t)"*+. "[r], { level, level, level }, 0 };
        }
#ifdef NUMABE
    RegisterMapSprites(path.c_str());
#endif
    world = LoadWorldRuntime(file);
    fclose(file);
    if (!world) fail("no world in " + path);

    for (Mesh* mesh = GetFirstMesh(world); mesh; mesh = GetNextMesh(mesh))
    {
        char name[256], mesh_path[4096];
        GetMeshName(mesh, name, sizeof name);
        ResolveMeshAssetPath(mesh_path, sizeof mesh_path, base_path, name);
        // Some meshes come only with the numabe engine. Git on Windows writes the links in
        // assets/meshes as files with a name.
        if (!std::filesystem::exists(mesh_path))
            snprintf(mesh_path, sizeof mesh_path, "numabe/assets/meshes/%s", name);
        else if (std::filesystem::file_size(mesh_path) < 100)
            snprintf(mesh_path, sizeof mesh_path, "assets/meshes/fixtures/%s", name);
        if (!UpdateMesh(mesh, mesh_path)) fail(std::string("cannot load mesh ") + mesh_path);
    }
    RebuildWorld(world, true);
    const std::chrono::duration<double> seconds = Clock::now() - start;
    fprintf(stderr, "%s: loaded in %.2f s without shadows\n", path.c_str(), seconds.count());
    float light[4] = { 1, 0, 1, .5f };
    if (shade) UpdateTerrainDark(terrain, world, light, false);

    printf("map %s glyphs %d%s\n", path.c_str(), glyphs, outdated ? " outdated" : "");
    QueryWorldItems(world, [](Inst*, Item* item, const float pos[3], float, int story_id, void*) {
        printf("item %d %d %g %g %g %d\n", (int)item->item_definition_id, (int)item->visual_style_id,
               pos[0], pos[1], pos[2], story_id);
    }, nullptr);
}

static float ground_at(float x, float y)
{
    double from[3] = { x, y, 1e6 }, down[3] = { 0, 0, -1 }, hit[3];
    if (!HitTerrain(terrain, from, down, hit, nullptr)) fail("a view is not on the terrain");
    return (float)hit[2];
}

static void shade_around(float x, float y, int distance, const std::string& path)
{
    std::ofstream out(path, std::ios::binary);
    const int middle[2] = { (int)floorf(x / VISUAL_CELLS), (int)floorf(y / VISUAL_CELLS) };
    float light[4] = { 1, 0, 1, .5f };
    for (int i = 0; i < GetTerrainPatches(terrain); i++)
    {
        PatchIndex& p = patches[i];
        if (std::max(abs(p.x - middle[0]), abs(p.y - middle[1])) > distance) continue;
        UpdateTerrainDark(terrain, &p, world, light, false);
        const uint64_t dark = GetTerrainDark(p.patch);
        out.write((const char*)&p.x, 4).write((const char*)&p.y, 4).write((const char*)&dark, 8);
    }
    if (!out) fail("cannot write " + path);
}

static void add_shadows(const std::string& map, const std::string& path, int part, int parts, double seconds)
{
    using Clock = std::chrono::steady_clock;
    load_map(map, false);
    const int64_t count = GetTerrainPatches(terrain);
    // A prime number of patches further each time, about the golden section of them.
    int64_t stride = (int64_t)(count * 0.618);
    const auto is_prime = [](int64_t n) {
        for (int64_t i = 2; i * i <= n; i++)
            if (n % i == 0) return false;
        return n > 1;
    };
    while (!is_prime(stride) || count % stride == 0) stride++;

    std::error_code none;
    const auto size = std::filesystem::file_size(path, none);
    int64_t done = none ? 0 : (int64_t)size / 16;
    // The last one may be incomplete.
    if (!none) std::filesystem::resize_file(path, done * 16);
    std::ofstream out(path, std::ios::binary | std::ios::app);
    float light[4] = { 1, 0, 1, .5f };
    const Clock::time_point start = Clock::now();
    const int64_t before = done;
    int64_t n = part + done * parts;
    for (; n < count; n += parts, done++)
    {
        if (std::chrono::duration<double>(Clock::now() - start).count() > seconds) break;
        PatchIndex& p = patches[n * stride % count];
        UpdateTerrainDark(terrain, &p, world, light, false);
        const uint64_t dark = GetTerrainDark(p.patch);
        out.write((const char*)&p.x, 4).write((const char*)&p.y, 4).write((const char*)&dark, 8);
        if (done % 256 == 0) out.flush();
    }
    if (!out.flush()) fail("cannot write " + path);
    const std::chrono::duration<double> time = Clock::now() - start;
    fprintf(stderr, "part %d of %d: %lld patches in %.0f s, %lld of %lld done\n", part, parts,
            (long long)(done - before), time.count(), (long long)done, (long long)((count - part + parts - 1) / parts));
}

// Like the trains of numabe/engine/classic_train.cpp.
static std::vector<Inst*> add_trains(const std::string& path, float clock)
{
    static const char* cars[] = { "7100_mc", "7200_m", "7300_tc" };
    std::vector<Inst*> added;
    std::ifstream trains(path);
    for (std::string line; std::getline(trains, line);)
    {
        if (line[0] == '#') continue;
        std::istringstream row(line);
        float seconds;
        int route, car;
        double tm[16] = {};
        row >> seconds >> route >> car;
        for (int i = 0; i < 16; i++)
            if (i % 4 != 3) row >> tm[i];
        tm[15] = 1;
        if (!row) fail("bad place of a train: " + line);
        if (seconds != clock) continue;
        const std::string name = std::string("tokyu_7000_") + cars[car] + ".akm";
        Mesh* mesh = LoadMesh(world, ("numabe/assets/meshes/tokyu/" + name).c_str(), name.c_str());
        if (!mesh) fail("cannot load mesh " + name);
        added.push_back(CreateInst(mesh, INST_VISIBLE, tm, "", -1));
    }
    if (added.empty()) fail("no trains at that time");
    return added;
}

int main(int argc, char** argv)
{
    const bool has_no_items = argc == 7 && std::string(argv[1]) == "shadows_without_items";
    const bool is_shadows = has_no_items || argc == 7 && std::string(argv[1]) == "shadows";
    if (argc != 4 && !is_shadows) fail("usage: record VIEWS TRAINS OUT_DIR");
    for (const auto& file : std::filesystem::directory_iterator("assets/sprites"))
        if (file.path().extension() == ".xp")
        {
            const std::string name = file.path().filename().string();
            LoadSprite(("assets/sprites/" + name).c_str(), name.c_str());
        }

    if (is_shadows)
    {
        scratch = std::filesystem::temp_directory_path().string();
        std::string map = argv[2];
        if (has_no_items)
        {
            map = std::string(argv[3]) + ".a3d";
            copy_without_items(argv[2], map);
        }
        add_shadows(map, argv[3], atoi(argv[4]), atoi(argv[5]), atof(argv[6]));
        return 0;
    }
    scratch = argv[3];
    std::ifstream views(argv[1]);
    if (!views) fail(std::string("cannot read ") + argv[1]);
    std::string loaded;
    for (std::string line; std::getline(views, line);)
    {
        if (line.empty() || line[0] == '#') continue;
        std::istringstream row(line);
        std::string name, map;
        float x, y, yaw;
        int perspective, last_frame, distance;
        row >> name >> map >> x >> y >> yaw >> perspective >> last_frame;
        if (!row) fail("bad view: " + line);
        const bool shade = !(row >> distance);
        if (map != loaded) load_map(map, shade);
        loaded = map;
        if (!shade) shade_around(x, y, distance, scratch + "/" + name + ".shadows");
        std::vector<Inst*> trains;
        if (float clock; row >> clock) trains = add_trains(argv[2], clock);

        float pos[3] = { x, y, ground_at(x, y) }, light[4] = { .5f, 0, .5f, .5f };
        int shift[2] = { 0, 0 };
        std::vector<AnsiCell> cells(WIDTH * HEIGHT);
        now = START_US;
        Renderer* renderer = CreateRenderer(now);
        for (int frame = 0; frame <= last_frame; frame++)
        {
#ifndef NUMABE
            extended_glyphs.clear();
#endif
            now = START_US + frame * 16666ull;
            Render(renderer, now, terrain, world, WATER_LEVEL, 1.f, yaw, pos, light, WIDTH, HEIGHT,
                   cells.data(), nullptr, shift, perspective != 0, nullptr, nullptr);
        }
        DeleteRenderer(renderer);
        for (Inst* car : trains) DeleteInst(car);
        std::ofstream out(scratch + "/" + name + ".cells", std::ios::binary);
        if (!out) fail("cannot write " + name);
        for (const AnsiCell& cell : cells) out.put(cell.gl).put(cell.fg).put(cell.bk);
#ifndef NUMABE
        if (!extended_glyphs.empty())
        {
            std::ofstream glyphs(scratch + "/" + name + ".glyphs");
            for (const auto& [index, id] : extended_glyphs) glyphs << index << ' ' << id << '\n';
        }
#endif
    }
    return 0;
}
