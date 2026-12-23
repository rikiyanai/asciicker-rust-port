// Records how the server of the C++ CP437 runtime moves characters.
// Run by record_step.sh, which also builds it against the sources of the runtime.
//
// Usage: record_step MAP PORT_DIR SCRATCH_DIR MOVES (from the root of the runtime's
// repository). Reads the movements in the file MOVES and prints the state after every step.

// The helpers and the stubs for the rest of the game are the same.
#define main record_main
#include "record.cpp"
#undef main

#include "mp_step.h"

// A block as the server places it, see SvrComputePlacedBlockTM.
static Inst* place_block(Mesh* cube, const float pos[3], float half_extent, float height)
{
    const double kz = height / 2;
    const double tm[16] = { half_extent, 0, 0, 0,  0, half_extent, 0, 0,  0, 0, kz, 0,
                            pos[0], pos[1], pos[2] + kz, 1 };
    return CreateInst(cube, INST_VISIBLE | INST_VOLATILE, tm, "placed_block", -1);
}

static void print(const char* name, int step, const MpStepState& state, const MpStepResult& result,
                  const std::vector<Inst*>& blocks)
{
    printf("%s %d", name, step);
    for (float v : { state.pos[0], state.pos[1], state.pos[2], state.vel[0], state.vel[1], state.vel[2],
                     state.yaw, state.player_dir })
        printf(" %.9g", v);
    printf(" %d %.9g %.9g %d %.9g %.9g", state.player_stp, state.slope, state.accum_contact, state.mat,
           state.impulse[0], state.impulse[1]);
    printf(" %d %d %.9g %.9g", (int)result.grounded, (int)result.landed, result.xy_vel, result.in_water);
    const MpSupportHit& support = result.support;
    int source = support.found ? support.source : MP_SUPPORT_NONE;
    for (Inst* block : blocks)
        if (support.found && support.world_inst_id == (uint64_t)(uintptr_t)block)
            source = MP_SUPPORT_PLACED_BLOCK;
    printf(" %d %.9g\n", source, support.found ? support.z : 0.f);
}

static void record_steps(const std::string& moves)
{
    Mesh* cube = LoadMesh(world, "assets/meshes/PicoCube.akm", "PicoCube.akm");
    if (!cube) fail("cannot load PicoCube.akm");

    printf("# What the server does: name step x y z speed_x speed_y speed_z yaw facing walk_counter\n"
           "# slope contact material impulse_x impulse_y grounded landed speed depth support support_z\n");
    for_each_row(moves, [&](std::istringstream& row) {
        std::string name, block_list, script;
        int mount;
        float x, y;
        row >> name >> mount >> x >> y >> block_list >> script;
        if (!row) return;

        const float ground = ground_at(x, y);
        std::vector<Inst*> blocks;
        if (block_list != "-")
        {
            std::istringstream parts(block_list);
            for (std::string part; std::getline(parts, part, ',');)
            {
                float at[3], half_extent, height;
                if (sscanf(part.c_str(), "%f:%f:%f:%f:%f", &at[0], &at[1], &at[2], &half_extent, &height) != 5)
                    fail("bad block " + part);
                const float pos[3] = { x + at[0], y + at[1], ground + at[2] };
                blocks.push_back(place_block(cube, pos, half_extent, height));
            }
        }

        MpStepState state = {};
        state.pos[0] = x;
        state.pos[1] = y;
        state.pos[2] = ground;
        state.player_stp = -1;
        state.accum_contact = 1;
        uint64_t time = START_US;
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
                const MpStepEnv env = MpStepBuildEnv(terrain, world, nullptr, time, WATER_LEVEL, (uint8_t)mount);
                MpStepResult result = {};
                state = MpStepOnce(state, input, env, &result);
                print(name.c_str(), ++step, state, result, blocks);
            }
        }
        for (Inst* block : blocks) DeleteInst(block);
    });
}

int main(int argc, char** argv)
{
    if (argc != 5) fail("usage: record_step MAP PORT_DIR SCRATCH_DIR MOVES");
    const std::string meshes = "ASCIICKER_ACTIVE_MESH_ROOT=" + std::string(argv[2]) + "/assets/meshes";
    putenv(strdup(meshes.c_str()));
    PatchIndex* patches = nullptr;
    load_map(argv[1], argv[3], &patches);
    record_steps(argv[4]);
    return 0;
}
