// Records how the server of numabe moves characters on a map that covers a sphere.
// Run by record_sphere.sh, which also builds it against the sources of the runtime.
//
// Usage: record_sphere MAP MOVES. Prints the sphere that belongs to the map and the state
// after every step of the movements in the file MOVES.

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <sstream>
#include <string>

#include "terrain.h"
#include "world.h"
#include "mp_step.h"
#include "server_state.h"

// SvrSetWorldGeometryMode, which server_tick.cpp cannot be linked for.
#include "geometry_mode.inc"

// ---- What the linked sources expect from the rest of the game ----

// Meshes do not matter on the sphere.
uint64_t a3dGetTime() { return 0; }
int bsp_tests, bsp_insts, bsp_nodes;
void QueryWorld(World*, int, double[][4], QueryWorldCB*, void*) {}
void QueryMesh(Mesh*, void (*)(float[9], uint8_t[12], float[9], uint8_t, uint32_t, void*), void*) {}
Inst* HitWorld(World*, double[3], double[3], double[3], double[3], bool, const HitFilter&, uint8_t*) { return nullptr; }
int GetMeshName(Mesh*, char*, int) { return 0; }
int GetMeshFaces(Mesh*) { return 0; }
int GetInstFlags(Inst*) { return 0; }
int GetInstStoryID(Inst*) { return 0; }
const char* GetInstName(Inst*) { return ""; }
void GetInstBBox(Inst*, double[6]) {}

[[noreturn]] static void fail(const std::string& message)
{
    fprintf(stderr, "record_sphere: %s\n", message.c_str());
    exit(1);
}

int main(int argc, char** argv)
{
    if (argc != 3) fail("usage: record_sphere MAP MOVES");
    FILE* map = fopen(argv[1], "rb");
    Terrain* terrain = map ? LoadTerrain(map) : nullptr;
    if (!terrain) fail("cannot load the map");
    fclose(map);

    static ServerState server;
    SvrSetWorldGeometryMode(&server, SVR_CURVATURE_KIND_SPHERICAL, terrain);
    printf("# The sphere: kappa anchor_x anchor_y anchor_z\n%.9g %.9g %.9g %.9g\n", server.curvature_kappa,
           server.curvature_anchor[0], server.curvature_anchor[1], server.curvature_anchor[2]);
    printf("# What the server does: name step x y z speed_x speed_y speed_z yaw facing walk_counter\n"
           "# contact impulse_x impulse_y grounded landed speed depth ground(3) east(3) distance_to_start\n");

    std::ifstream moves(argv[2]);
    if (!moves) fail(std::string("cannot read ") + argv[2]);
    for (std::string line; std::getline(moves, line);)
    {
        if (line.empty() || line[0] == '#') continue;
        std::istringstream row(line);
        std::string name, script;
        int mount;
        float x, y;
        row >> name >> mount >> x >> y >> script;
        double from[3] = { x, y, 1e6 }, down[3] = { 0, 0, -1 }, hit[4];
        if (!row || !HitTerrain(terrain, from, down, hit)) fail("bad line " + line);

        const float start[3] = { x, y, (float)hit[2] };
        MpStepState state = {};
        memcpy(state.pos, start, sizeof start);
        state.player_stp = -1;
        state.accum_contact = 1;
        uint64_t time = 1000000;
        int step = 0;
        std::istringstream parts(script);
        for (std::string part; std::getline(parts, part, ',');)
        {
            int steps, jump = 0;
            float push[2] = { 0, 0 }, up = 0;
            MpStepInput input = {};
            if (sscanf(part.c_str(), "%d:%f:%f:%f:%d:%f:%f:%f", &steps, &input.x_force, &input.y_force,
                       &input.yaw, &jump, &push[0], &push[1], &up) < 4)
                fail("bad movement " + part);
            input.fly = up != 0;
            input.z_force = up;
            state.impulse[0] += push[0];
            state.impulse[1] += push[1];
            for (int i = 0; i < steps; i++)
            {
                input.jump = jump && i == 0;
                time += 15000;
                MpStepEnv env = MpStepBuildEnv(terrain, nullptr, nullptr, time, SVR_WATER_LEVEL, (uint8_t)mount);
                env.curvature_present = server.curvature_present;
                env.curvature_kind = server.curvature_kind;
                env.curvature_kappa = server.curvature_kappa;
                memcpy(env.curvature_anchor, server.curvature_anchor, sizeof env.curvature_anchor);
                MpStepResult result = {};
                state = MpStepOnce(state, input, env, &result);
                // numabe turns the -1 of those who stand into this, which means walking.
                if (state.player_stp == INT32_MAX) state.player_stp = -1;

                printf("%s %d", name.c_str(), ++step);
                for (float v : { state.pos[0], state.pos[1], state.pos[2], state.vel[0], state.vel[1],
                                 state.vel[2], state.yaw, state.player_dir })
                    printf(" %.9g", v);
                printf(" %d %.9g %.9g %.9g %d %d %.9g %.9g", state.player_stp, state.accum_contact,
                       state.impulse[0], state.impulse[1], (int)result.grounded, (int)result.landed,
                       result.xy_vel, result.in_water);
                for (double v : state.s3_ground) printf(" %.17g", v);
                for (double v : state.s3_east) printf(" %.17g", v);
                printf(" %.9g\n", MpStepS3Distance(env, start, state.pos));
            }
        }
    }
    return 0;
}
