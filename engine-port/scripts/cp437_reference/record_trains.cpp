// Records where the cars of the trains are, for tests/trains.rs. Built by record_trains.sh
// with the numabe engine.
//
// Usage: record TOWN_FOLDER (from the root of the runtime's repository)
//
// Prints, for some times of the timetable, the place of every car that is on its track:
// seconds, route, car and the matrix by columns without its last row.

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <string>

#include "terrain.h"
#include "world.h"
#include "render.h"
#include "sprite.h"
#include "sprite_registry.h"
#include "enemygen.h"
#include "inventory.h"
#include "render_internal.h"
#include "stubs.h"
#include "engine/classic_train.cpp"

[[noreturn]] static void fail(const std::string& message)
{
    fprintf(stderr, "record_trains: %s\n", message.c_str());
    exit(1);
}

int main(int argc, char** argv)
{
    if (argc != 2) fail("usage: record TOWN_FOLDER");
    const std::string folder = argv[1], path = folder + "/output.a3d";
    const std::string meshes = std::filesystem::absolute(folder + "/meshes").string();
    putenv(strdup(("ASCIICKER_ACTIVE_MESH_ROOT=" + meshes).c_str()));
    snprintf(base_path, sizeof base_path, "./numabe/");
    snprintf(g_loaded_a3d_path, sizeof g_loaded_a3d_path, "%s", path.c_str());

    FILE* file = fopen(path.c_str(), "rb");
    if (!file) fail("cannot read " + path);
    terrain = LoadTerrain(file);
    if (!terrain || fseek(file, 256 * 64 * sizeof(MatCell), SEEK_CUR)) fail("no terrain in " + path);
    world = LoadWorldRuntime(file);
    fclose(file);
    if (!world) fail("no world in " + path);
    for (Mesh* mesh = GetFirstMesh(world); mesh; mesh = GetNextMesh(mesh))
    {
        char name[256], mesh_path[4096];
        GetMeshName(mesh, name, sizeof name);
        ResolveMeshAssetPath(mesh_path, sizeof mesh_path, base_path, name);
        if (!UpdateMesh(mesh, mesh_path)) fail(std::string("cannot load mesh ") + mesh_path);
    }
    RebuildWorld(world, true);

    printf("# seconds route car matrix\n");
    for (int quarter = 0; quarter <= 4 * 160; quarter += 5)
    {
        ClassicTrainsTick(world, 1000000 + quarter * 250000ull);
        if (!ClassicTrainsCount()) fail("no trains");
        for (int r = 0; r < g_trains.routes; r++)
            for (int c = 0; c < g_trains.route[r].cars; c++)
            {
                const TrainCar& car = g_trains.route[r].car[c];
                if (!car.visible) continue;
                double tm[16];
                GetInstTM(car.inst, tm);
                printf("place %g %d %d", g_trains.clock_s, r, c);
                for (int i = 0; i < 16; i++)
                    if (i % 4 != 3) printf(" %.9g", tm[i]);
                printf("\n");
            }
    }
    return 0;
}
