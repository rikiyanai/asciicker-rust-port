// Draws maps with the CP437 renderer, for tests/map_parity.rs. Built by
// record_map_frames.sh, once with each of the two engines.
//
// Usage: record VIEWS OUT_DIR (from the root of the runtime's repository)
//
// Writes OUT_DIR/<view>.cells with glyph, foreground and background of every cell of a
// view, <view>.glyphs with cell and id of every glyph outside of code page 437 (only the
// engine in engine/), and prints the items of every map in the order in which the server finds them.
//
// The glyph profiles of the maps name an older version of the glyph manifest, so the engines
// refuse to load these maps. The recorder corrects the hash in a copy of the profile; the
// output marks these maps with "outdated". Nothing else is changed.

#include <algorithm>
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

// What LoadGame (mainmenu.cpp) does.
static void load_map(const std::string& path)
{
    // A map can have a folder with its own meshes.
    const std::string meshes = std::filesystem::absolute(path).parent_path().string() + "/meshes";
    const std::string variable = "ASCIICKER_ACTIVE_MESH_ROOT=";
    putenv(strdup((std::filesystem::is_directory(meshes) ? variable + meshes : variable).c_str()));

    if (world) DeleteWorld(world);
    if (terrain) DeleteTerrain(terrain);
    FILE* file = fopen(path.c_str(), "rb");
    if (!file) fail("cannot read " + path);
    terrain = LoadTerrain(file);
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
    float light[4] = { 1, 0, 1, .5f };
    UpdateTerrainDark(terrain, world, light, false);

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

int main(int argc, char** argv)
{
    if (argc != 3) fail("usage: record VIEWS OUT_DIR");
    for (const auto& file : std::filesystem::directory_iterator("assets/sprites"))
        if (file.path().extension() == ".xp")
        {
            const std::string name = file.path().filename().string();
            LoadSprite(("assets/sprites/" + name).c_str(), name.c_str());
        }

    scratch = argv[2];
    std::ifstream views(argv[1]);
    if (!views) fail(std::string("cannot read ") + argv[1]);
    std::string loaded;
    for (std::string line; std::getline(views, line);)
    {
        if (line.empty() || line[0] == '#') continue;
        std::istringstream row(line);
        std::string name, map;
        float x, y, yaw;
        int perspective, last_frame;
        row >> name >> map >> x >> y >> yaw >> perspective >> last_frame;
        if (!row) fail("bad view: " + line);
        if (map != loaded) load_map(map);
        loaded = map;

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
