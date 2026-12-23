// Records the minimap on the real map, with places that try out its rules.

#include <set>

#include "render.h"
#include "a3d_load_context.h"
#include "minimap_renderer.h"
#include "render_frame_input.h"
#include "terrain.h"
#include "world.h"
#include "world_minimap_markers.h"

#include "record_ui.h"

extern Terrain* terrain;
extern World* world;
extern Material mat[256];
extern char base_path[1024];

static std::ofstream create(const std::string& path) { return std::ofstream(path, std::ios::binary); }

#include "copy_map.inc"
}

static void load_map(const char* map)
{
    const std::string copy = output + "/map.a3d";
    for (const std::string& name : copy_without_items(map, copy)) load_sprite(name);
    FILE* file = fopen(copy.c_str(), "rb");
    terrain = LoadTerrain(file);
    for (Material& m : mat)
        if (fread(m.shade, sizeof(MatCell), 64, file) != 64) fail("no materials");
    world = LoadWorldRuntime(file);
    fclose(file);
    if (!terrain || !world) fail("cannot load the map");
    for (Mesh* mesh = GetFirstMesh(world); mesh; mesh = GetNextMesh(mesh))
    {
        char name[256];
        GetMeshName(mesh, name, sizeof name);
        const std::string path = assets + "/meshes/" + name;
        if (!UpdateMesh(mesh, path.c_str())) fail("cannot load mesh " + path);
    }
    RebuildWorld(world, true);
}

static void set_markers(float x, float y)
{
    struct Place { const char *name, *label; float dx, dy; uint8_t fg, glyph, type; };
    static const Place places[] = {
        { "Building_7.002", "Hidden", 200, 100, 0x0B, 'B', 1 },
        { "far_mill.001", "", 340, 100, 0x0C, 'M', 1 },
        { "mill", "Near mill", 150, 100, 0x0D, 'M', 0 },
        { "pub", "PPub", -400, -200, 0x0E, 'P', 1 },
        { "same cell", "Never drawn", -399, -201, 0x0E, 'X', 1 },
        { "long", "A label that is much wider than the whole map", 0, 260, 0x0A, 'L', 0 },
        { "right edge", "", 700, -100, 0x0F, 'R', 0 },
        { "numabe_station", "", 500, 100, 0x2A, 'S', 1 },
        { "beside_the-player", "", 60, 10, 0x31, 'b', 0 },
        { "outside", "", 900, 0, 0x31, 'o', 0 },
        { "corner", "SW", -767, -383, 0x31, 'c', 0 },
    };
    MinimapMarker *head = nullptr, *tail = nullptr;
    for (const Place& place : places)
    {
        auto* marker = (MinimapMarker*)calloc(1, sizeof(MinimapMarker));
        *marker = { strdup(place.name), strdup(place.label), x + place.dx, y + place.dy,
            place.fg, place.glyph, place.type, nullptr, tail };
        (tail ? tail->next : head) = marker;
        tail = marker;
    }
    ReplaceMinimapMarkerList(head, tail);
}

void record_minimap(const char* map)
{
    load_map(map);
    Recording out("minimap");
    // Straight east and west, where C++ draws the arrow of the player correctly.
    const float views[][4] = {
        { 8, 10, 90, 1 }, { 120.5f, -40.25f, 270, 0 }, { -350, 220, 90, 0 }, { 600, 600, 270, 1 },
    };
    for (auto [width, height] : SIZES)
        for (int i = 0; i < 4; i++)
        {
            const auto [x, y, dir, has_places] = views[i];
            if (has_places) set_markers(x, y);
            else ReplaceMinimapMarkerList(nullptr, nullptr);
            auto* input = (RenderFrameInput*)calloc(1, sizeof(RenderFrameInput));
            for (int n = 0; n < 6; n++)
            {
                MinimapNpcDot& npc = input->npc_dots[input->npc_dot_count++];
                npc.pos[0] = x + 90 * n - 300;
                npc.pos[1] = y + 60 * n - 100;
                npc.is_enemy = n % 2;
                npc.has_data = 1;
                MinimapRemoteDot& remote = input->remote_dots[input->remote_dot_count++];
                remote.pos[0] = x + 90 * n - 300;
                remote.pos[1] = y - 50 * n + 100;
                remote.alive = n != 2;
            }
            Grid grid(width, height);
            MinimapRenderer::Render(grid.cells.data(), width, height, x, y, 123.456f, dir,
                -30.25f, 1.5f, world, terrain, 55, input);
            out.add(std::to_string(i), grid);
            free(input);
        }
    Grid small(41, 36);
    MinimapRenderer::Render(small.cells.data(), 41, 36, 8, 10, 0, 90, 0, 1, world, terrain, 55, nullptr);
    out.add("0", small);
}
