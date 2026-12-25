// Draws maps as spheres with the renderer in numabe, for tests/sphere_parity.rs. Built by
// record_sphere_frames.sh.
//
// Usage: record VIEWS ACTORS OUT_DIR (from the root of the runtime's repository)
//
// Writes glyph, foreground and background of every cell to OUT_DIR/<view>.cells and those of a
// small screen with the minimap to OUT_DIR/<view>.minimap.cells.

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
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
#include "render_internal.h"
#include "render_frame_input.h"
#include "minimap_renderer.h"
#include "world_minimap_markers.h"
#include "matrix_curved.h"
#include "stubs.h"
void RegisterMapSprites(const char* a3d_path);

static const uint64_t START_US = 1000000;
static const float WATER_LEVEL = 55;
static const int WIDTH = 240, HEIGHT = 135;
static const int MINIMAP_WIDTH = 60, MINIMAP_HEIGHT = 30;

[[noreturn]] static void fail(const std::string& message)
{
    fprintf(stderr, "record_sphere_frames: %s\n", message.c_str());
    exit(1);
}

// What LoadGame (mainmenu.cpp) does, and what Render (game_render_bridge.cpp) does in the first
// frames: it computes the shadows, as if the map were flat.
static void load_map(const std::string& path)
{
    if (world) DeleteWorld(world);
    if (terrain) DeleteTerrain(terrain);
    FILE* file = fopen(path.c_str(), "rb");
    if (!file) fail("cannot read " + path);
    terrain = LoadTerrain(file);
    if (!terrain) fail("no terrain in " + path);
    for (Material& m : mat)
        if (fread(m.shade, sizeof(MatCell), 64, file) != 64) fail("no materials in " + path);
    RegisterMapSprites(path.c_str());
    world = LoadWorldRuntime(file);
    fclose(file);
    if (!world) fail("no world in " + path);
    for (Mesh* mesh = GetFirstMesh(world); mesh; mesh = GetNextMesh(mesh))
    {
        char name[256], mesh_path[4096];
        GetMeshName(mesh, name, sizeof name);
        ResolveMeshAssetPath(mesh_path, sizeof mesh_path, base_path, name);
        // Git on Windows writes the links in assets/meshes as files with a name.
        if (std::filesystem::exists(mesh_path) && std::filesystem::file_size(mesh_path) < 100)
            snprintf(mesh_path, sizeof mesh_path, "assets/meshes/fixtures/%s", name);
        if (!UpdateMesh(mesh, mesh_path)) fail(std::string("cannot load mesh ") + mesh_path);
    }
    RebuildWorld(world, true);
    float light[4] = { 1, 0, 1, .5f };
    UpdateTerrainDark(terrain, world, light, false);
}

static float ground_at(float x, float y)
{
    double from[3] = { x, y, 1e6 }, down[3] = { 0, 0, -1 }, hit[3];
    if (!HitTerrain(terrain, from, down, hit, nullptr)) fail("a view is not on the terrain");
    return (float)hit[2];
}

// Sprites on the ground of the map that is loaded.
static void add_actors(const std::string& path, const std::string& map)
{
    std::ifstream actors(path);
    if (!actors) fail("cannot read " + path);
    for (std::string line; std::getline(actors, line);)
    {
        if (line.empty() || line[0] == '#') continue;
        std::istringstream row(line);
        std::string on, name;
        float pos[3], yaw;
        int anim, frame, reps[4] = {};
        row >> on >> name >> pos[0] >> pos[1] >> yaw >> anim >> frame;
        if (!row) fail("bad actor: " + line);
        if (on != map) continue;
        pos[2] = ground_at(pos[0], pos[1]);
        Sprite* sprite = LoadSprite(("assets/sprites/" + name).c_str(), name.c_str());
        if (!sprite) fail("cannot load " + name);
        CreateInst(world, sprite, INST_VISIBLE | INST_USE_TREE, pos, yaw, anim, frame, reps, name.c_str(), -1);
    }
    RebuildWorld(world, true);
}

static void write_cells(const std::string& path, const std::vector<AnsiCell>& cells)
{
    std::ofstream out(path, std::ios::binary);
    if (!out) fail("cannot write " + path);
    for (const AnsiCell& cell : cells) out.put(cell.gl).put(cell.fg).put(cell.bk);
}

// Places and actors in all directions from the player.
static void add_dots(RenderFrameInput& input, float x, float y)
{
    MinimapMarker *head = nullptr, *tail = nullptr;
    for (int n = 0; n < 8; n++)
    {
        const float angle = n * (float)M_PI / 4 + .3f, way = 50 + 27 * n;
        const float dx = way * cosf(angle), dy = way * sinf(angle);
        MinimapNpcDot& npc = input.npc_dots[input.npc_dot_count++];
        npc.pos[0] = x + dx;
        npc.pos[1] = y + dy;
        npc.is_enemy = n % 2;
        npc.has_data = 1;
        MinimapRemoteDot& remote = input.remote_dots[input.remote_dot_count++];
        remote.pos[0] = x - dy;
        remote.pos[1] = y - dx;
        remote.alive = true;
        auto* marker = (MinimapMarker*)calloc(1, sizeof(MinimapMarker));
        const char name[] = { 'p', char('0' + n), 0 };
        *marker = { strdup(name), strdup(""), x - dx, y + dy, uint8_t(40 + n), uint8_t('A' + n), 0, nullptr, tail };
        (tail ? tail->next : head) = marker;
        tail = marker;
    }
    ReplaceMinimapMarkerList(head, tail);
}

int main(int argc, char** argv)
{
    if (argc != 4) fail("usage: record VIEWS ACTORS OUT_DIR");
    for (const auto& file : std::filesystem::directory_iterator("assets/sprites"))
        if (file.path().extension() == ".xp")
        {
            const std::string name = file.path().filename().string();
            LoadSprite(("assets/sprites/" + name).c_str(), name.c_str());
        }
    std::ifstream views(argv[1]);
    if (!views) fail(std::string("cannot read ") + argv[1]);
    std::string loaded;
    for (std::string line; std::getline(views, line);)
    {
        if (line.empty() || line[0] == '#') continue;
        std::istringstream row(line);
        std::string name, map;
        float kappa, anchor[3], x, y, up, yaw, turn, pitch;
        int first_person;
        row >> name >> map >> kappa >> anchor[0] >> anchor[1] >> anchor[2] >> x >> y >> up >> yaw >> turn
            >> first_person >> pitch;
        if (!row) fail("bad view: " + line);
        if (map != loaded)
        {
            load_map(map);
            add_actors(argv[2], map);
        }
        loaded = map;

        // The frame of someone who did not walk yet, then turned as if carried around.
        double g[4], e[4], n[4], u[4], ground[3], east[3];
        const double R = SphericalCurvatureRadius(kappa);
        curved_to_embedding(R, (double)x - anchor[0], (double)y - anchor[1], 0, g);
        curved_world_frame(R, (double)x - anchor[0], (double)y - anchor[1], 0, e, n, u);
        const double a = turn * ASCK_CURVED_PI / 180;
        for (int i = 0; i < 3; i++)
        {
            ground[i] = g[i];
            east[i] = cos(a) * e[i] + sin(a) * n[i];
        }

        float pos[3] = { x, y, ground_at(x, y) + up }, light[4] = { .5f, 0, .5f, .5f };
        int shift[2] = { 0, 0 };
        std::vector<AnsiCell> cells(WIDTH * HEIGHT);
        now = START_US;
        Renderer* renderer = CreateRenderer(now);
        // See record.cpp.
        renderer->sprites_alloc_size = 4096;
        renderer->sprites_alloc =
            (SpriteRenderBuf*)calloc(renderer->sprites_alloc_size, sizeof(SpriteRenderBuf));
        RendererSetCurvatureFromPublished(renderer, 1, ASCK_CURVATURE_KIND_SPHERICAL, kappa, anchor);
        RendererSetS3AuthoritativePose(renderer, 1, ground, east, pos[2], yaw);
        RendererSetS3CameraView(renderer, first_person, pitch);
        Render(renderer, now, terrain, world, WATER_LEVEL, 1.f, yaw, pos, light, WIDTH, HEIGHT,
               cells.data(), nullptr, shift, true, nullptr, nullptr);
        const std::string path = std::string(argv[3]) + "/" + name;
        write_cells(path + ".cells", cells);

        auto* dots = (RenderFrameInput*)calloc(1, sizeof(RenderFrameInput));
        add_dots(*dots, x, y);
        std::vector<AnsiCell> minimap(MINIMAP_WIDTH * MINIMAP_HEIGHT);
        MinimapRenderer::Render(minimap.data(), MINIMAP_WIDTH, MINIMAP_HEIGHT, x, y, pos[2], 90, yaw, 1,
            world, terrain, WATER_LEVEL, dots, nullptr, renderer);
        write_cells(path + ".minimap.cells", minimap);
        free(dots);
        DeleteRenderer(renderer);
    }
    return 0;
}
