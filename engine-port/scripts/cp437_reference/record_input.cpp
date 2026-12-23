// Records what the Classic runtime (numabe/) makes of input, snapshots and weather, for
// the tests that compare the port with it. Run by record_input.sh, which also builds it
// against the sources of the runtime.
//
// Usage: record_input GOLDEN_DIR

#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <random>
#include <string>

// Included to get at their static functions and state.
#include "engine/gamepad.cpp"
#include "engine/network_ingest_snapshot.cpp"
#include "engine/weather.cpp"

#include "engine/camera_state.h"
#include "engine/debug_telemetry_state.h"
#include "engine/game_session.h"
#include "engine/local_player_authority.h"
#include "platform/input_backend.h"

char base_path[1024] = "./";
#ifdef _WIN32
extern "C" int no_printf_count(int) { return 0; }
extern "C" { int (*__imp__set_printf_count_output)(int) = no_printf_count; }
#endif

// ---- Helpers ----

static std::mt19937 generator(437);

static int between(int low, int high)
{
    return low + (int)(generator() % (unsigned)(high - low + 1));
}

static bool chance(int percent) { return between(1, 100) <= percent; }

static FILE* create(const std::string& path, const char* format)
{
    FILE* file = fopen(path.c_str(), "wb");
    if (!file)
    {
        fprintf(stderr, "cannot write %s\n", path.c_str());
        exit(1);
    }
    fprintf(file, "# Recorded by record_input.cpp: %s\n", format);
    return file;
}

template <typename T> static T* zeroed() { return (T*)calloc(1, sizeof(T)); }

// ---- Movement ----

enum { NO_CONTACT, MOUSE_WALK, FINGER_WALK, MOUSE_DRAG, FINGER_TURN, WALK_AND_TURN, CONTACTS };

static void set_contact(InputState& input, int id, int action, const int from[2], const int at[2])
{
    InputState::Contact& contact = input.contact[id];
    contact.action = action;
    contact.drag = 1;
    for (int i = 0; i < 2; i++)
    {
        contact.drag_from[i] = from[i];
        contact.pos[i] = at[i];
    }
}

static void record_forces(const std::string& path)
{
    // The bits of `keys`.
    const int KEYS[] = {
        A3D_W, A3D_A, A3D_S, A3D_D, A3D_UP, A3D_LEFT, A3D_DOWN, A3D_RIGHT, A3D_LSHIFT, A3D_RSHIFT,
        A3D_INSERT, A3D_PAGEDOWN, A3D_F2, A3D_E, A3D_DELETE, A3D_PAGEUP, A3D_F1, A3D_Q, A3D_2, A3D_X
    };
    FILE* out = create(path, "elapsed_us yaw width height columns shift keys inventory fly bee contact "
                             "from_x from_y at_x at_y margin pad_x pad_y pad_left pad_right look : x y z yaw");
    InputState* input = zeroed<InputState>();
    LocalPlayerState* player = zeroed<LocalPlayerState>();
    CameraState* camera = zeroed<CameraState>();
    GameSession* session = zeroed<GameSession>();
    UiState* ui = zeroed<UiState>();
    DebugTelemetryState* debug = zeroed<DebugTelemetryState>();
    ui->menu_depth = -1;

    for (int i = 0; i < 1500; i++)
    {
        memset(input, 0, sizeof *input);
        const int elapsed = chance(5) ? 600000 : between(0, 60000);
        const float yaw = between(-18000, 18000) / 100.0f;
        input->size[0] = between(300, 2600);
        input->size[1] = between(200, 1500);
        session->render_size[0] = input->size[0] / between(5, 16);
        const int contact = chance(40) ? NO_CONTACT : between(1, CONTACTS - 1);
        ui->show_inventory = chance(20);
        camera->scene_shift = ui->show_inventory && chance(80) ? 39 : 0;

        unsigned keys = 0;
        for (int k = 0; k < 20; k++)
            if (chance(12))
            {
                keys |= 1u << k;
                input->key[KEYS[k] >> 3] |= 1 << (KEYS[k] & 7);
            }
        // While a contact or the mouse turns the player the runtime forgets about flying.
        session->fly_mode = contact <= FINGER_WALK && chance(30);
        const bool bee = chance(15);
        player->prev_grounded = bee;
        player->mount_state = bee ? MOUNT::BEE : MOUNT::NONE;

        int from[2], at[2];
        for (int k = 0; k < 2; k++)
        {
            from[k] = between(0, input->size[k] - 1);
            at[k] = between(0, input->size[k] - 1);
        }
        int margin = 0;
        switch (contact)
        {
            case MOUSE_WALK: set_contact(*input, 0, InputState::Contact::FORCE, from, at); break;
            case FINGER_WALK: set_contact(*input, 1, InputState::Contact::FORCE, from, at); break;
            case MOUSE_DRAG:
                set_contact(*input, 0, InputState::Contact::TORQUE, from, at);
                input->contact[0].start_yaw = yaw;
                break;
            case WALK_AND_TURN:
                set_contact(*input, 1, InputState::Contact::FORCE, from, at);
                // fall through
            case FINGER_TURN:
                margin = chance(50) ? 1 : -1;
                set_contact(*input, 2, InputState::Contact::TORQUE, from, at);
                input->contact[2].margin = margin;
                break;
        }
        const bool has_pad = chance(30);
        const int PAD_AXES[] = { 0, 1, 4, 5 };
        for (int axis : PAD_AXES)
            input->pad_axis[axis] = has_pad ? between(axis < 4 ? -32767 : 0, 32767) : 0;
        camera->s3_first_person = chance(15);
        const float look = camera->s3_first_person && !session->fly_mode ? between(-300, 300) * 0.15f : 0.0f;
        camera->s3_look_yaw_delta = look;
        player->prev_yaw = yaw;

        // The render bridge lets no time pass after a stall.
        const bool stall = elapsed > 500000;
        const uint64_t now = 5000000;
        PhysicsIO io;
        PrepareLocalMovementStepIO(*input, *player, *camera, *session, *ui, *debug, true, true, 0, now,
                                   stall ? now : now - elapsed, stall, nullptr, &io);
        fprintf(out, "%d %.2f %d %d %d %d %x %d %d %d %d %d %d %d %d %d %d %d %d %d %.2f : %.6f %.6f %.6f %.2f\n",
                elapsed, yaw, input->size[0], input->size[1], session->render_size[0], camera->scene_shift,
                keys, ui->show_inventory, session->fly_mode, bee, contact, from[0], from[1], at[0], at[1], margin,
                input->pad_axis[0], input->pad_axis[1], input->pad_axis[4], input->pad_axis[5], look,
                io.x_force, io.y_force, io.z_force, io.yaw);
    }
    fclose(out);
}

// ---- Gamepad ----

static uint8_t random_output()
{
    const int kind = between(0, 9);
    if (kind == 0) return 0xFF;
    if (kind < 6) return 0x80 | between(0, 14);
    return (chance(30) ? 0x40 : 0) | between(0, 5);
}

static void write_changes(FILE* out, const uint32_t* changes, int count)
{
    for (int i = 0; i < count; i++)
        fprintf(out, " %c%u=%d", changes[i] >> 16 & 1 ? 'b' : 'a', changes[i] >> 24, (int16_t)(changes[i] & 0xFFFF));
    fputc('\n', out);
}

static void record_gamepad(const std::string& path)
{
    FILE* out = create(path, "'map axes buttons bytes : outputs', then 'a axis value : changes' and "
                             "'b button value : changes'");
    for (int i = 0; i < 120; i++)
    {
        const int axes = between(1, 8), buttons = between(1, 20);
        uint8_t map[256];
        memset(map, 0xFF, sizeof map);
        for (int axis = 0; axis < axes; axis++)
        {
            const int kind = between(0, 5);
            map[2 * axis] = kind == 0 ? between(0xFC, 0xFE) : random_output();
            // A trigger may not be negated and cannot be a button.
            const bool is_trigger = kind == 1;
            if (is_trigger) map[2 * axis] = between(0, 5);
            map[2 * axis + 1] = kind <= 1 ? map[2 * axis] : random_output();
            if (kind > 1 && map[2 * axis] == map[2 * axis + 1]) map[2 * axis + 1] = 0xFF;
        }
        for (int button = 0; button < buttons; button++)
        {
            const int input = 2 * axes + button;
            map[input] = random_output();
            // The runtime takes two such buttons for the halves of an axis.
            if (map[input] == map[input - 1]) map[input] = 0xFF;
        }
        ConnectGamePad("test", axes, buttons, map);
        fprintf(out, "map %d %d ", axes, buttons);
        for (int input = 0; input < 2 * axes + buttons; input++) fprintf(out, "%02x", map[input]);
        fputs(" :", out);
        for (int16_t value : gamepad_axis_output) fprintf(out, " %d", value);
        for (int16_t value : gamepad_button_output) fprintf(out, " %d", value);
        fputc('\n', out);

        for (int event = 0; event < 60; event++)
        {
            const bool is_axis = chance(60);
            const int input = is_axis ? between(0, axes - 1) : between(0, buttons - 1);
            int value = chance(20) ? 0 : chance(30) ? 32767 : between(is_axis ? -32767 : 0, 32767);
            // Lowest value of a hat switch: released.
            if (is_axis && map[2 * input] >= 0xFC && map[2 * input] < 0xFF && chance(30)) value = -32768;
            uint32_t changes[4];
            const int count = is_axis ? UpdateGamePadAxis(input, value, changes) : UpdateGamePadButton(input, value, changes);
            fprintf(out, "%c %d %d :", is_axis ? 'a' : 'b', input, value);
            write_changes(out, changes, count);
        }
        DisconnectGamePad();
    }
    fclose(out);
}

// ---- Sounds of snapshots ----

static FILE* sounds;

void AudioWalk(int foot, int volume, int, int material) { fprintf(sounds, " step:%d", volume); }
void AudioJump(int volume, int) { fprintf(sounds, " jump:%d", volume); }
void AudioAttack(int volume, int, int) { fprintf(sounds, " attack:%d", volume); }
void AudioHurt(int volume, int) { fprintf(sounds, " hurt:%d", volume); }
void AudioDie(int volume, int) { fprintf(sounds, " die:%d", volume); }

static void record_snapshots(const std::string& path)
{
    sounds = create(path, "id removed alive hp attacking moving x y z tick : sounds. The listener is at 0 0 0");
    Game* game = zeroed<Game>();
    STRUCT_SNAPSHOT_ENTITY actors[4];
    memset(actors, 0, sizeof actors);
    for (int i = 0; i < 4; i++)
    {
        actors[i].entity_id = i + 1;
        actors[i].life_state = LIFE_STATE::ALIVE;
        actors[i].hp = 100;
        for (float& v : actors[i].pos) v = between(-300, 300) / 10.0f;
    }
    for (uint32_t tick = 100; tick < 700; tick += between(1, 4))
        for (STRUCT_SNAPSHOT_ENTITY& actor : actors)
        {
            actor.last_authoritative_tick = tick;
            const bool is_removed = chance(2);
            actor.state_flags = is_removed ? SNAPSHOT_STATE_REMOVE : 0;
            if (chance(15)) actor.hp = between(0, 100);
            if (chance(5)) actor.life_state = LIFE_STATE::DEAD;
            if (chance(20)) actor.life_state = LIFE_STATE::ALIVE;
            if (chance(25)) actor.combat_state = chance(50) ? COMBAT_STATE::ATTACKING : 0;
            if (chance(10)) actor.locomotion_state = chance(70) ? LOCOMOTION_STATE::MOVING : 0;
            for (float& v : actor.pos)
                if (chance(70)) v += between(-10, 10) / 10.0f;
            if (chance(3)) actor.pos[2] = between(-700000, 700000);
            fprintf(sounds, "%d %d %d %d %d %d %.9g %.9g %.9g %u :", actor.entity_id, is_removed,
                    actor.life_state == LIFE_STATE::ALIVE, actor.hp, actor.combat_state == COMBAT_STATE::ATTACKING,
                    actor.locomotion_state == LOCOMOTION_STATE::MOVING, actor.pos[0], actor.pos[1], actor.pos[2], tick);
            ObserveSnapshotAudioTransition(game, &actor, false);
            fputc('\n', sounds);
        }
    fclose(sounds);
}

// ---- Weather ----

static void record_weather(const std::string& path)
{
    FILE* out = create(path, "'update time_us level x y z', then now and then 'state intensity wind_x wind_y "
                             "flakes' and 'flake index x y z vx vy vz birth lifetime glyph r g b'");
    CreateWeather();
    uint64_t time = 1000000;
    float player[3] = { 10, -20, 130 };
    for (int frame = 0; frame < 4000; frame++)
    {
        if (frame % 800 == 5) SetWeather((frame / 800 + 1) % 4);
        // Now and then a frame takes too long to count.
        time += frame % 700 == 699 ? 1500000 : between(8000, 50000);
        player[0] += between(-10, 10) / 10.0f;
        player[1] += between(-10, 10) / 10.0f;
        UpdateWeather(time, player[0], player[1], player[2]);
        fprintf(out, "update %llu %d %.4f %.4f %.4f\n", (unsigned long long)time, GetWeather(), player[0], player[1], player[2]);
        if (frame % 100 != 99) continue;
        const ParticlePool& pool = weather->pool;
        fprintf(out, "state %.6f %.6f %.6f %d\n", weather->intensity, weather->wind[0], weather->wind[1], pool.count);
        for (int i = 0; i < pool.count; i += 1 + pool.count / 6)
        {
            const Particle& p = pool.particles[i];
            fprintf(out, "flake %d %.4f %.4f %.4f %.5f %.5f %.5f %llu %llu %d %d %d %d\n", i, p.pos[0], p.pos[1], p.pos[2],
                    p.vel[0], p.vel[1], p.vel[2], (unsigned long long)p.birth, (unsigned long long)p.lifetime, p.glyph,
                    p.fg[0], p.fg[1], p.fg[2]);
        }
    }
    fclose(out);
}

int main(int argc, char** argv)
{
    if (argc != 2)
    {
        fprintf(stderr, "usage: record_input GOLDEN_DIR\n");
        return 1;
    }
    const std::string golden = argv[1];
    record_forces(golden + "/forces.txt");
    record_gamepad(golden + "/gamepad.txt");
    record_snapshots(golden + "/snapshots.txt");
    record_weather(golden + "/weather.txt");
    return 0;
}
