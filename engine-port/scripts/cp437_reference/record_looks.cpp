// Records the appearances, the rapture and the other things that are drawn over a frame, as
// the C++ CP437 runtime has them. Run by record_looks.sh.
//
// Usage: record_looks MAP PORT_DIR SCRATCH_DIR (from the root of the runtime's repository)

#define main record_main
#include "record.cpp"
#undef main

#include "actor_visual_profile_runtime.h"
#include "appearance_skin_selection.h"
#include "character.h"
#include "protocol/protocol_common.h"
#include "rapture_beam.h"
#include "rapture_standoff.h"
#include "rapture_timeline.h"
#include "render_frame_input.h"
#include "render_rapture_anchor.h"
#include "snapshot_npc_sprite_data_tag.h"

// `PaintTerrain` of engine/game.cpp, which can not be linked without the whole game.
#include "paint_terrain.inc"

static std::string hex(uint32_t value)
{
    char text[16];
    snprintf(text, sizeof text, "%08x", value);
    return text;
}

// All digits a float needs to be read back exactly.
static std::string exact(float value)
{
    char text[32];
    snprintf(text, sizeof text, "%.9g", value);
    return text;
}

// ---- The table of actor sheets ----

static bool is_invisible(const AnsiCell& cell)
{
    return (cell.bk == SPRITE_TRANSPARENT_INDEX &&
            (cell.fg == SPRITE_TRANSPARENT_INDEX || cell.gl == 0 || cell.gl == 32)) ||
           (cell.gl == 219 && cell.fg == SPRITE_TRANSPARENT_INDEX);
}

// Size, layout, anchors and cells. The compiler of the table fills invisible cells differently
// from the sheets, so they count as empty. It also takes the transparent half beside a swoosh for
// color 255, which happens to be transparent again, but not in the darker reflections.
static std::string describe(const Sprite* sprite)
{
    std::ostringstream out;
    out << sprite->projs << ' ' << sprite->angles << ' ';
    for (int i = 0; i < sprite->anims; i++) out << (i ? "," : "") << sprite->anim[i].length;
    out << ' ' << sprite->atlas[0].width << 'x' << sprite->atlas[0].height;
    const int columns = sprite->frames / sprite->angles;
    uint32_t hash = FNV_START;
    for (int i = 0; i < sprite->frames; i++)
    {
        const Sprite::Frame& frame = sprite->atlas[i];
        const bool reflected = sprite->projs == 2 && i % columns >= columns / 2;
        const int* anchor = sprite->atlas[reflected ? sprite->frames - 1 : 0].ref;
        if (memcmp(anchor, frame.ref, sizeof frame.ref)) fail("frames with different anchors");
        for (int c = 0; c < frame.width * frame.height; c++)
        {
            const AnsiCell& cell = frame.cell[c];
            const bool is_spoiled = reflected && cell.gl >= 220 && cell.gl <= 223 && cell.bk == 175;
            const uint8_t bk = is_spoiled ? SPRITE_TRANSPARENT_INDEX : cell.bk;
            const uint8_t bytes[4] = { cell.fg, bk, cell.gl, cell.spare }, empty[4] = {};
            hash = fnv1a(hash, is_invisible(cell) ? empty : bytes, 4);
        }
    }
    for (int i : { 0, sprite->frames - 1 })
    {
        const int* anchor = sprite->atlas[i].ref;
        out << ' ' << anchor[0] << ',' << anchor[1] << ',' << anchor[2];
    }
    out << ' ' << hex(hash);
    return out.str();
}

static void record_table(const std::string& path)
{
    auto out = create(path);
    out << "# Every look the runtime knows:\n"
           "# skin kind mount rig head chest weapon shield | projections angles animation-lengths\n"
           "# frame-size anchor reflected-anchor hash-of-cells | animation when none, idle, moving,\n"
           "# airborne | frames at ticks 0-20 in the first animation\n";
    for (int i = 0; i < kCompiledActorVisualRowCount; i++)
    {
        const CompiledActorVisualRow& row = kCompiledActorVisualRows[i];
        const CompiledActorVisualKey& key = row.key;
        for (uint16_t style : { key.head_style_id, key.chest_style_id, key.weapon_style_id, key.shield_style_id })
            if (style != 0 && style != 500) fail("a style nobody expected");
        if (key.actor_style_id || key.variation_id || key.future_slot_kind_ids[0]) fail("a key nobody expected");
        out << key.skin_id << ' ' << key.presentation_kind_id << ' ' << key.mount_id << ' ' << key.rig_id << ' '
            << key.head_item_id << ' ' << key.chest_item_id << ' ' << key.weapon_item_id << ' '
            << key.shield_item_id << " | ";
        uint8_t failure = 0;
        const Sprite* sprite = LoadActorVisualProfileCellPayloadSprite(&row, &failure);
        if (failure) fail(std::string("cannot load ") + row.id);
        out << describe(sprite) << " |";
        for (uint8_t track : row.locomotion_anim_track) out << ' ' << (int)track;
        out << " |";
        for (uint32_t tick = 0; tick <= 20; tick++)
            out << ' ' << ComputeFrameByPlayback(row.playback_mode, tick, sprite->anim[0].length, row.steady_frame_index);
        out << '\n';
    }
    out << "marker | " << describe(ActorVisualProfileFailMarkerSprite()) << '\n';
}

static void record_catalog(const std::string& path)
{
    auto out = create(path);
    out << "# item id slot mount swing-kind use swing-ticks swing-range projectile-speed placeable\n"
           "# break-power durability place-distance half-width height slug sprite mesh\n";
    for (const AppearanceCatalogItemDef& item : kAppearanceCatalogItems)
    {
        if (item.explicit_pickup_only != item.placeable || strcmp(item.world_sprite_path, item.inventory_sprite_path) ||
            item.spawns_projectile_on_swing != (item.projectile_units_per_tick > 0))
            fail("an item nobody expected");
        out << "item " << item.id << ' ' << item.slot_kind_id << ' ' << item.mount_definition_id << ' '
            << item.swing_presentation_kind_id << ' ' << (int)item.gameplay_kind << ' '
            << (int)item.swing_presentation_ticks << ' ' << exact(item.swing_range_units) << ' '
            << exact(item.projectile_units_per_tick) << ' ' << (int)item.placeable << ' '
            << (int)item.block_break_power << ' ' << item.placed_durability << ' '
            << exact(item.place_distance_units) << ' ' << exact(item.collision_radius_units) << ' '
            << exact(item.collision_height_units) << ' ' << item.slug << ' ' << item.world_sprite_path << ' '
            << (item.world_mesh_path ? item.world_mesh_path : "-") << '\n';
    }
    out << "# mount id state rig\n";
    for (const AppearanceCatalogMountDef& mount : kAppearanceCatalogMounts)
        out << "mount " << mount.id << ' ' << (int)mount.runtime_mount_state << ' ' << mount.rig_id << '\n';
    out << "# profile id skin slug may-equip next-skin\n";
    for (const AppearanceCatalogProfileDef& profile : kAppearanceCatalogProfiles)
        out << "profile " << profile.id << ' ' << profile.skin_definition_id << ' ' << profile.slug << ' '
            << (int)AppearanceCatalogProfileAllowsEquipment(profile.id) << ' '
            << kAppearanceSelectableSkins[NextAppearanceSelectableSkinIndex(profile.id)].alias << '\n';
    out << "# skin name profile\n";
    for (const char* name : { "", "default", "wallace", "WALLACE", "Grandma", "dracula", "witch", "gromit", "nobody" })
    {
        char field[APPEARANCE_REQUESTED_SKIN_CAP] = {};
        strcpy(field, name);
        const int skin = ResolveAppearanceSkinRequest(field, sizeof field, nullptr);
        out << "skin " << (*name ? name : "-") << ' ' << kAppearanceSelectableSkins[skin].appearance_profile_id << '\n';
    }
}

// ---- The functions of the rapture ----

static void record_rapture(const std::string& path)
{
    auto out = create(path);
    out << "# state tick phase progress body-offset body-visible dissolve ufo-offset ufo-visible beam-length ufo-frame\n";
    for (uint32_t tick = 0; tick <= 200; tick++)
    {
        const RapturePhase p = RaptureEval(tick);
        out << "state " << tick << ' ' << (int)p.phase << ' ' << exact(p.t01) << ' ' << exact(p.body_z_offset) << ' '
            << (int)p.body_visible << ' ' << exact(p.body_dissolve01) << ' ' << exact(p.ufo_z_offset) << ' '
            << (int)p.ufo_visible << ' ' << exact(p.beam_len01) << ' ' << RaptureUfoFrame(tick, 4) << '\n';
    }

    out << "# row rows row half-width reach\n";
    const int heights[] = { 2, 6, 10, 14 };
    for (int rows : heights)
        for (int row = 0; row <= RaptureBeamMaxRow(rows); row++)
            out << "row " << rows << ' ' << row << ' ' << exact(RaptureBeamHalfWidth(row, rows)) << ' '
                << RaptureBeamRowScan(row, rows) << '\n';

    out << "# beam rows seed tick hash of kind, glyph, band and shadow for rows -1 to 20 and columns -20 to 20\n";
    for (int rows : heights)
        for (uint32_t seed : { 1u, 4242u, 0xfffffff0u })
            for (uint32_t tick = 52; tick <= 124; tick++)
            {
                uint32_t hash = FNV_START;
                for (int row = -1; row <= 20; row++)
                    for (int dx = -20; dx <= 20; dx++)
                    {
                        const RaptureBeamCell c =
                            RaptureBeamCellAt(dx, row, rows, RaptureEval(tick).beam_len01, tick, seed);
                        const uint8_t bytes[4] = { c.kind, c.glyph, c.band, c.shadow };
                        hash = fnv1a(hash, bytes, sizeof bytes);
                    }
                out << "beam " << rows << ' ' << seed << ' ' << tick << ' ' << hex(hash) << '\n';
            }

    out << "# shade kind glyph band shadow is-sprite hash of the lit cells for 256 colors\n";
    struct { uint8_t kind, glyph, bands; } kinds[] = {
        { RAPTURE_BEAM_CORE, 219, 4 }, { RAPTURE_BEAM_EDGE, 176, 4 }, { RAPTURE_BEAM_MOTE, 250, 1 },
        { RAPTURE_BEAM_MOTE, 15, 1 },  { RAPTURE_BEAM_GLOW, 0, 4 },   { RAPTURE_BEAM_RING, 0, 1 } };
    for (const auto& kind : kinds)
        for (uint8_t band = 0; band < kind.bands; band++)
            for (uint8_t shadow = 0; shadow <= 2; shadow++)
                for (bool is_sprite : { false, true })
                {
                    uint32_t hash = FNV_START;
                    for (int color = 0; color < 256; color++)
                    {
                        uint8_t cell[3] = { 'x', (uint8_t)color, (uint8_t)(color * 7) };
                        const RaptureBeamCell light = { kind.kind, kind.glyph, band, shadow };
                        RaptureBeamShade(&cell[0], &cell[1], &cell[2], (uint8_t)(color * 13), light, is_sprite);
                        hash = fnv1a(hash, cell, sizeof cell);
                    }
                    out << "shade " << (int)kind.kind << ' ' << (int)kind.glyph << ' ' << (int)band << ' '
                        << (int)shadow << ' ' << is_sprite << ' ' << hex(hash) << '\n';
                }

    out << "# dissolve amount-of-255 hash of the 256 colors\n";
    for (int amount : { 0, 1, 32, 64, 96, 128, 192, 254, 255 })
    {
        uint32_t hash = FNV_START;
        for (int color = 0; color < 256; color++)
        {
            const uint8_t faded = (uint8_t)RaptureDissolvePaletteIndex(color, amount / 255.0f);
            hash = fnv1a(hash, &faded, 1);
        }
        out << "dissolve " << amount << ' ' << hex(hash) << '\n';
    }

    out << "# radius footprint companion retreat\n"
        << "radius " << exact(RaptureFootprintRadiusWorld()) << ' ' << exact(RaptureCompanionStandoffRadius()) << ' '
        << exact(RaptureNpcRetreatRadius()) << '\n';
    out << "# companion x y was-moving moving goal-x goal-y distance force-x force-y\n"
           "# retreat x y retreats force-x force-y\n"
           "# walk world-x world-y force-x force-y yaw\n"
           "# with the body at 3 -2\n";
    const float body[2] = { 3, -2 };
    const float places[][2] = { { 3, -2 },  { 3.005f, -2 }, { 4, 0 },    { 17, -2 },      { 16.5f, -2.5f },
                                { -9, 4 },  { 3, 11 },      { 3, 12.5f }, { 3, 14.2f },   { -20, -30 },
                                { 50, 50 }, { 3, -15.9f },  { 3, -14 },  { 15.6f, -2 } };
    for (const auto& at : places)
    {
        for (bool was_moving : { false, true })
        {
            const RaptureStandoffStep s = RaptureCompanionStandoffStep(body, at, RaptureCompanionStandoffRadius(), was_moving);
            out << "companion " << exact(at[0]) << ' ' << exact(at[1]) << ' ' << was_moving << ' ' << s.move << ' '
                << exact(s.goal[0]) << ' ' << exact(s.goal[1]) << ' ' << exact(s.dist_to_goal) << ' '
                << exact(s.force[0]) << ' ' << exact(s.force[1]) << '\n';
        }
        float force[2], turned[2], yaw;
        const bool retreats = RaptureNpcRetreatStep(body, at, RaptureNpcRetreatRadius(), force);
        out << "retreat " << exact(at[0]) << ' ' << exact(at[1]) << ' ' << retreats << ' ' << exact(force[0]) << ' '
            << exact(force[1]) << '\n';
        RaptureNpcIntentFromWorld(at, turned, &yaw);
        out << "walk " << exact(at[0]) << ' ' << exact(at[1]) << ' ' << exact(turned[0]) << ' ' << exact(turned[1])
            << ' ' << exact(yaw) << '\n';
    }
}

// ---- Scenes ----

struct Scene
{
    std::string name;
    std::istringstream view;
    std::vector<std::string> things;
};

static const uint32_t AUTHORITATIVE_TICK = 5000;

static void render_scene(Scene& scene, const std::string& scratch)
{
    const int WIDTH = 240, HEIGHT = 135;
    float x, y, yaw;
    int perspective;
    scene.view >> x >> y >> yaw >> perspective;
    if (!scene.view) fail("bad scene " + scene.name);

    now = START_US;
    RenderFrameInput input;
    memset(&input, 0, sizeof input);
    input.valid = true;
    input.tracking = { -1, -1 };
    input.authoritative_tick = AUTHORITATIVE_TICK;
    input.ufo_sprite = load_sprite("ufo.xp", "ufo.xp");
    Character character;
    memset(&character, 0, sizeof character);
    input.remote.local_player = &character;
    bool has_character = false;

    std::vector<Inst*> added;
    for (const std::string& thing : scene.things)
    {
        std::istringstream row(thing);
        std::string kind;
        row >> kind;
        auto place = [&](float pos[3]) {
            float above;
            row >> pos[0] >> pos[1] >> above;
            pos[2] = ground_at(pos[0], pos[1]) + above;
        };
        if (kind == "bolt")
        {
            RenderProjectileLine& line = input.projectile_lines[input.projectile_line_count++];
            uint64_t age;
            place(line.from);
            place(line.to);
            row >> age;
            line.spawn_stamp = now - age;
            line.active = 1;
        }
        else if (kind == "block")
        {
            float pos[3], half, height;
            place(pos);
            row >> half >> height;
            double tm[16] = {};
            tm[0] = tm[5] = half;
            tm[10] = height;
            tm[15] = 1;
            for (int i = 0; i < 3; i++) tm[12 + i] = pos[i];
            Mesh* mesh = FindOrLoadMesh(world, "assets/meshes/legacy_yy_block_mesh.akm", "assets/meshes/legacy_yy_block_mesh.akm");
            if (!mesh) fail("no block mesh");
            added.push_back(CreateInst(mesh, INST_VISIBLE | INST_USE_TREE | INST_VOLATILE, tm, "block", 1));
        }
        else
        {
            std::string sheet;
            row >> sheet;
            float pos[3], dir;
            int frame = 0, reps[4] = {};
            place(pos);
            row >> dir;
            void* data = nullptr;
            Sprite* sprite = load_sprite(sheet + ".xp", sheet + ".xp");
            int animation = 0;
            if (kind == "dead" || kind == "player")
            {
                if (has_character) fail("only one player fits into scene " + scene.name);
                has_character = true;
            }
            if (kind == "dead")
            {
                uint32_t ticks;
                row >> ticks;
                character.life_state = LIFE_STATE::DEAD;
                character.presentation_started_tick = AUTHORITATIVE_TICK - ticks;
                pos[2] = RaptureBodyZ(pos[2], ticks);
                frame = (int)ComputeFrameByPlayback(ACTOR_VISUAL_PLAYBACK_DIRECTION_REVERSE_CLAMP, ticks, sprite->anim[0].length, 0);
                data = &character;
                RenderAppendRaptureAnchor(&input, character.presentation_started_tick, pos, AUTHORITATIVE_TICK, AUTHORITATIVE_TICK);
            }
            else
            {
                row >> animation >> frame;
                if (kind == "npc") data = (void*)kSnapshotNpcBodySpriteDataTag;
                else if (kind == "player") data = &character;
                else if (kind != "item") fail("unknown thing " + kind);
            }
            Inst* inst = CreateInst(world, sprite, INST_VISIBLE | INST_USE_TREE | INST_VOLATILE, pos, dir, animation, frame, reps, nullptr, -1);
            SetInstSpriteData(inst, data);
            added.push_back(inst);
            if (kind == "npc")
            {
                auto& npc = input.snapshot_npcs.visuals[input.snapshot_npcs.npc_count++];
                npc.inst = inst;
                row >> npc.hp >> npc.max_hp;
            }
        }
        if (!row) fail("bad line in scene " + scene.name + ": " + thing);
    }

    float pos[3] = { x, y, ground_at(x, y) }, light[4] = { .5f, 0, .5f, .5f };
    int shift[2] = { 0, 0 };
    std::vector<AnsiCell> cells(WIDTH * HEIGHT);
    Renderer* renderer = CreateRenderer(now);
    Render(renderer, now, terrain, world, WATER_LEVEL, 1.f, yaw, pos, light, WIDTH, HEIGHT, cells.data(), nullptr,
           shift, perspective != 0, &input, nullptr);
    auto out = create(scratch + "/" + scene.name + ".cells");
    for (const AnsiCell& cell : cells) out.put(cell.gl).put(cell.fg).put(cell.bk);

    for (Inst* inst : added) DeleteInst(inst);
}

static void record_scenes(const std::string& path, const std::string& scratch)
{
    std::vector<Scene> scenes;
    for_each_row(path, [&](std::istringstream& row) {
        std::string first, rest;
        row >> first;
        if (first == "scene")
        {
            Scene scene;
            row >> scene.name;
            std::getline(row, rest);
            scene.view.str(rest);
            scenes.push_back(std::move(scene));
        }
        else if (scenes.empty()) fail("a thing before the first scene");
        else scenes.back().things.push_back(row.str());
    });
    for (Scene& scene : scenes) render_scene(scene, scratch);
}

// ---- Decals ----

static void record_decals(const PatchIndex* index, const std::string& path)
{
    std::vector<PatchIndex> patches(index, index + GetTerrainPatches(terrain));
    std::sort(patches.begin(), patches.end(), [](const PatchIndex& a, const PatchIndex& b) {
        return a.y != b.y ? a.y < b.y : a.x < b.x;
    });
    auto out = create(path);
    out << "# Splashes painted one after another: x y radius material, cells painted by it, and the hash of\n"
           "# the material words of all patches, sorted by y and x, after it\n";
    const float splashes[][3] = { { 0.3f, 15.2f, 2.5f }, { 8, 16, 2 },         { 7.9f, 15.9f, 0.6f }, { -0.4f, 20.6f, 1.3f },
                                  { 80, 70, 0.4f },      { -470, 226.5f, 2.5f }, { 1000, 1000, 2 } };
    for (const auto& splash : splashes)
    {
        float xy[2] = { splash[0], splash[1] };
        auto count = [&] {
            int painted = 0;
            for (const PatchIndex& patch : patches)
                for (int i = 0; i < 64; i++) painted += (GetTerrainVisualMap(patch.patch)[i] & 0xff) == 5;
            return painted;
        };
        const int before = count();
        PaintTerrain(xy, splash[2], 5);
        uint32_t hash = FNV_START;
        for (const PatchIndex& patch : patches) hash = fnv1a(hash, GetTerrainVisualMap(patch.patch), 128);
        out << exact(xy[0]) << ' ' << exact(xy[1]) << ' ' << exact(splash[2]) << " 5 " << count() - before << ' '
            << hex(hash) << '\n';
    }
}

int main(int argc, char** argv)
{
    if (argc != 4) fail("usage: record_looks MAP PORT_DIR SCRATCH_DIR");
    const std::string port = argv[2], scratch = argv[3], golden = port + "/tests/golden/cp437_looks";
    const std::string meshes = "ASCIICKER_ACTIVE_MESH_ROOT=" + port + "/assets/meshes";
    putenv(strdup(meshes.c_str()));

    record_table(golden + "/table.txt");
    record_catalog(golden + "/catalog.txt");
    record_rapture(golden + "/rapture.txt");
    PatchIndex* patches = nullptr;
    load_map(argv[1], scratch, &patches);
    record_scenes(golden + "/scenes.txt", scratch);
    record_decals(patches, golden + "/decals.txt");
    return 0;
}
