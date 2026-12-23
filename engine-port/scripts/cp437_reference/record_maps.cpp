// Prints what the C++ map loaders read from A3D files, for tests/a3d_maps.rs of the crate
// asciicker-sim. Built by record_maps.sh, once with each of the two engines.
//
// Usage: record_maps MAP... (from the root of the runtime's repository)
//
// Numbers with a fraction are printed as their bits. Records are sorted, because the
// engines keep them in different orders.

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <string>
#include <vector>

#include "terrain.h"
#include "world_internal.h"
#include "sprite.h"
#include "enemygen.h"
#include "inventory.h"
#include "stubs.h"

static std::vector<std::string> records;

static void add(std::string& record, int value) { record += ' ' + std::to_string(value); }
static void add(std::string& record, float value)
{
    uint32_t bits;
    memcpy(&bits, &value, sizeof bits);
    char text[16];
    snprintf(text, sizeof text, " %08x", bits);
    record += text;
}
static void add(std::string& record, double value)
{
    uint64_t bits;
    memcpy(&bits, &value, sizeof bits);
    char text[32];
    snprintf(text, sizeof text, " %016llx", (unsigned long long)bits);
    record += text;
}
static void add(std::string& record, const char* text) { record += std::string(" [") + (text ? text : "") + ']'; }

static uint32_t fnv1a(uint32_t hash, const void* data, size_t size)
{
    for (size_t i = 0; i < size; i++)
        hash = (hash ^ ((const uint8_t*)data)[i]) * 16777619u;
    return hash;
}
static const uint32_t FNV_START = 2166136261u;

static void record_instance(Inst* inst, int version)
{
    if (inst->flags & INST_VOLATILE) return; // the editor's copies of items
    std::string record;
    if (inst->inst_type == Inst::MESH)
    {
        MeshInst* i = (MeshInst*)inst;
        record = "mesh";
        add(record, i->mesh->name);
        add(record, i->name);
        for (double v : i->tm) add(record, v);
        add(record, i->flags);
        add(record, i->story_id);
#ifdef NUMABE
        add(record, i->material_key_override ? (int)i->material_key : -1);
        record += ' ' + std::to_string(version >= 6 ? (unsigned long long)i->persistent_uid : 0ull);
#else
        record += " -1 0";
#endif
    }
    else if (inst->inst_type == Inst::SPRITE)
    {
        SpriteInst* i = (SpriteInst*)inst;
        record = "sprite";
        add(record, i->sprite->name);
        for (float v : i->pos) add(record, v);
        add(record, i->yaw);
        add(record, i->anim);
        add(record, i->frame);
        for (int v : i->reps) add(record, v);
        add(record, i->flags);
        add(record, i->story_id);
    }
    else
    {
        ItemInst* i = (ItemInst*)inst;
        record = "item";
        add(record, (int)i->item->item_definition_id);
        add(record, (int)i->item->visual_style_id);
        add(record, (int)i->item->presentation_kind_id);
        add(record, (int)i->item->count);
        for (float v : i->pos) add(record, v);
        add(record, i->yaw);
        add(record, i->flags);
        add(record, i->story_id);
    }
    records.push_back(record);
}

static void record_map(const std::string& path)
{
    FILE* file = fopen(path.c_str(), "rb");
    if (!file) { fprintf(stderr, "cannot read %s\n", path.c_str()); exit(1); }
    printf("map %s\n", path.c_str());

    PatchIndex* patches = nullptr;
    terrain = LoadTerrain(file, &patches);
    if (!terrain) { fprintf(stderr, "no terrain in %s\n", path.c_str()); exit(1); }
    uint32_t hash = FNV_START;
    const int patch_count = GetTerrainPatches(terrain);
    for (int i = 0; i < patch_count; i++)
    {
        const int32_t at[2] = { patches[i].x, patches[i].y };
        const uint16_t diag = GetTerrainDiag(patches[i].patch);
        hash = fnv1a(hash, at, sizeof at);
        hash = fnv1a(hash, GetTerrainVisualMap(patches[i].patch), 128);
        hash = fnv1a(hash, GetTerrainHeightMap(patches[i].patch), 50);
        hash = fnv1a(hash, &diag, sizeof diag);
    }
    printf("terrain %d %08x\n", patch_count, hash);

    hash = FNV_START;
    for (Material& m : mat)
    {
        if (fread(m.shade, sizeof(MatCell), 64, file) != 64) exit(1);
        hash = fnv1a(hash, m.shade, sizeof(MatCell) * 64);
    }
    printf("materials %08x\n", hash);

    int32_t version = 0;
    const long start_of_world = ftell(file);
    if (fread(&version, 4, 1, file) != 1) exit(1);
    version = version < 0 ? -version : 0;
    fseek(file, start_of_world, SEEK_SET);

    records.clear();
    World* loaded = LoadWorldForEditor(file);
    printf(loaded ? "world %d\n" : "world %d refused\n", version);
    if (loaded)
    {
        for (Inst* i = loaded->head_inst; i; i = i->next) record_instance(i, version);
        if (loaded->has_player_start)
        {
            std::string record = "start";
            for (float v : loaded->player_start_pos) add(record, v);
            add(record, loaded->player_start_yaw);
            add(record, loaded->player_start_dir);
            records.push_back(record);
        }
        FreeEnemyGens();
        LoadEnemyGens(file);
        for (EnemyGen* g = enemygen_head; g; g = g->next)
        {
            std::string record = "generator";
            for (float v : g->pos) add(record, v);
            for (int v : { g->alive_max, g->revive_min, g->revive_max, g->armor, g->helmet, g->shield,
                           g->sword, g->crossbow }) add(record, v);
            records.push_back(record);
        }
        FreeMinimapMarkers();
        LoadMinimapMarkers(file);
        for (MinimapMarker* m = GetFirstMinimapMarker(); m; m = GetNextMinimapMarker(m))
        {
            std::string record = "marker";
            add(record, m->name);
            add(record, m->label);
            add(record, m->x);
            add(record, m->y);
            for (int v : { m->fg, m->glyph, m->type }) add(record, v);
            records.push_back(record);
        }
        std::sort(records.begin(), records.end());
        for (const std::string& record : records) puts(record.c_str());
    }
    fclose(file);
    // Everything else is left to the end of the program.
}

int main(int argc, char** argv)
{
    for (const auto& file : std::filesystem::directory_iterator("assets/sprites"))
        if (file.path().extension() == ".xp")
        {
            const std::string name = file.path().filename().string();
            LoadSprite(("assets/sprites/" + name).c_str(), name.c_str());
        }
    for (int i = 1; i < argc; i++) record_map(argv[i]);
    return 0;
}
