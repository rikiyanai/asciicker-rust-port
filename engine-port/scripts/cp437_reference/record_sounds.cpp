// Records the steps, landings and jumps that are heard while the C++ CP437 runtime
// moves somebody, for the tests that compare the port with it. Run by record_sounds.sh.
//
// Usage: record_sounds MAP PORT_DIR SCRATCH_DIR (from the root of the runtime's repository)

// The map and the helpers are those of the other recorder, but not its silence.
#define main record_everything
#define AudioWalk SilentWalk
#define AudioJump SilentJump
#include "record.cpp"
#undef AudioJump
#undef AudioWalk
#undef main

static std::ofstream sounds;
static std::string moment;

void AudioWalk(int foot, int volume, int, int material)
{
    sounds << moment << " step " << volume << ' ' << foot << ' ' << material << '\n';
}

void AudioJump(int volume, int) { sounds << moment << " jump " << volume << '\n'; }

int main(int argc, char** argv)
{
    if (argc != 4) fail("usage: record_sounds MAP PORT_DIR SCRATCH_DIR");
    const std::string port = argv[2], dir = port + "/tests/golden/cp437_sounds";
    const std::string meshes = "ASCIICKER_ACTIVE_MESH_ROOT=" + port + "/assets/meshes";
    putenv(strdup(meshes.c_str()));
    PatchIndex* patches = nullptr;
    load_map(argv[1], argv[3], &patches);

    sounds = create(dir + "/sounds.txt");
    sounds << "# What the runtime plays: name step 'step' volume foot(0 lands) surface | name step 'jump' volume\n";
    for_each_row(dir + "/moves.txt", [&](std::istringstream& row) {
        std::string name, script;
        float x, y;
        row >> name >> x >> y >> script;
        if (!row) return;

        uint64_t time = START_US;
        float start[3] = { x, y, ground_at(x, y) };
        Physics* physics = CreatePhysics(terrain, world, start, 0, 0, time, PHYSICS_CREATE_EXACT_POS);
        PhysicsIO io;
        memset(&io, 0, sizeof io);
        io.water = WATER_LEVEL;
        LocalPhysicsActorProfile actor;
        actor.kind = LocalPhysicsActorProfile::HUMAN;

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
                moment = name + ' ' + std::to_string(++step);
                Animate(physics, time += 15000, &io, &actor, true);
            }
        }
        DeletePhysics(physics);
    });
    return 0;
}
