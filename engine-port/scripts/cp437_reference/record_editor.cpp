// Runs scripts of commands with the C++ editor (editor/asciiid.cpp) without a window, for
// tests/commands.rs of the crate asciicker-editor. Built by record_editor.sh.
//
// Usage: record_editor OUT_DIR SCRIPT   (from the root of the runtime's repository)
//
// Each line is a command for ProcessMCPCommand. Lines with a ! are for what the editor only
// does with the mouse or its panels: they call the functions behind them. $OUT in a line is
// OUT_DIR and $ASSETS the folder with the meshes and maps.

#define main asciiid_main
#include "asciiid.inc"
#undef main

#include <algorithm>
#include <filesystem>
#include <fstream>
#include <sstream>
#include <string>
#include <vector>

// What the editor expects from the platform and the game. All that is not here does
// nothing, see record_editor.sh.
extern "C" int no_printf_count(int) { return 0; }
extern "C" { int (*__imp__set_printf_count_output)(int) = no_printf_count; }
A3D_WND* wnd_head = nullptr;
Game* prime_game = nullptr;
Sprite* keyb_sprite[5] = {};
Sprite* caps_sprite[3] = {};
char g_mcp_ui_capture_dir[1024], g_mcp_clean_capture_dir[1024], g_mcp_capture_path[1024];
uint64_t a3dGetTime() { static uint64_t now = 0; return now += 1000; }
Item* CreateItem() { return (Item*)calloc(1, sizeof(Item)); }
void DestroyItem(Item* item) { free(item); }
bool a3dGetCurDir(char* path, int size) { return getcwd(path, size) != nullptr; }
bool a3dSetCurDir(const char* path) { return chdir(path) == 0; }
// The editor ends if it can not compile its shaders.
PFN_glCreateShader _glptr_glCreateShader = [](GLenum) -> GLuint { return 1; };
PFN_glCreateProgram _glptr_glCreateProgram = []() -> GLuint { return 1; };
PFN_glGetShaderiv _glptr_glGetShaderiv = [](GLuint, GLenum, GLint* value) { *value = 1; };
PFN_glGetProgramiv _glptr_glGetProgramiv = [](GLuint, GLenum, GLint* value) { *value = 1; };
int a3dListDir(const char* path, bool (*visit)(A3D_DirItem, const char*, void*), void* cookie)
{
    std::vector<std::string> names;
    std::error_code error;
    for (const auto& entry : std::filesystem::directory_iterator(path, error))
        if (entry.is_regular_file())
            names.push_back(entry.path().filename().string());
    std::sort(names.begin(), names.end());
    for (const std::string& name : names)
        visit(A3D_FILE, name.c_str(), cookie);
    return (int)names.size();
}

static void place_mesh(double x, double y, double z, const double nrm[3])
{
    double hit[3] = { x, y, z };
    double hit_nrm[3] = { nrm[0], nrm[1], nrm[2] };
    double inst_tm[16];
#include "mesh_matrix.inc"
    URDO_Create(active_mesh, INST_USE_TREE | INST_VISIBLE, inst_tm, -1);
    RebuildWorld(world);
}

static void place_sprite(double x, double y, double z)
{
    double hit[3] = { x, y, z };
    const int flags = INST_USE_TREE | INST_VISIBLE;
    SpritePrefs* sp = (SpritePrefs*)GetSpriteCookie(active_sprite);
#include "sprite_place.inc"
    RebuildWorld(world);
}

static void place_item(double x, double y, double z, int index)
{
    float pos[3] = { (float)x, (float)y, (float)z };
    const EditorBundleItemChoice* choice = &editor_bundle_items[index];
    Item* item = CreateItem();
    item->item_definition_id = choice->item_definition_id;
    item->visual_style_id = choice->visual_style_id;
    item->presentation_kind_id = choice->presentation_kind_id;
    item->count = 1;
    item->purpose = Item::EDIT;
    item->inst = CreateInst(world, item, INST_USE_TREE | INST_VISIBLE, pos, 0, -1);
    RebuildWorld(world);
}

static void apply_theme(int i)
{
    URDO_Open();
    for (int m = 0; m < kPaletteCount; m++)
        URDO_Material(m);
    URDO_Palette(active_palette);
    const uint8_t* colors = CachedThemePalette(i);
    memcpy(pal[active_palette].rgb, colors, 3 * kPaletteCount);
    for (int m = 0; m < kPaletteCount; m++)
    {
        for (int row = 0; row < MaterialGridRows(); row++)
            for (int col = 0; col < MaterialGridCols(); col++)
            {
                MatCell* cell = MaterialGridCell(m, row, col);
                const PaletteTheme& theme = g_palette_themes[i];
                memcpy(cell->fg, ThemeRemapColor(cell->fg, theme.fg, theme.accent, colors), 3);
                memcpy(cell->bg, ThemeRemapColor(cell->bg, theme.fg, theme.accent, colors), 3);
            }
        MaterialGridCommit(m);
    }
    URDO_Close();
}

static void material_row(const std::string& what, std::istringstream& args)
{
    int id, row;
    args >> id >> row;
    URDO_Open();
    URDO_Material(id);
    if (what == "left") MaterialGridRotateRowLeft(id, row);
    if (what == "right") MaterialGridRotateRowRight(id, row);
    if (what == "peak")
    {
        bool foreground;
        float percent;
        args >> foreground >> percent;
        MatCell snapshot[kMaterialGridColCount];
        CopyMaterialRow(id, row, snapshot);
        ApplyRowChannelPercentFromSnapshot(id, row, snapshot, foreground, percent);
    }
    MaterialGridCommit(id);
    URDO_Close();
}

static void run(const std::string& line)
{
    std::istringstream args(line);
    std::string name;
    args >> name;
    if (name == "!seed") { int seed; args >> seed; fast_srand(seed); }
    else if (name == "!stamp")
    {
        double x, y;
        int mode;
        args >> x >> y >> br_radius >> br_alpha >> brush_shape >> mode >> br_limit >> probe_z;
        Stamp(x, y, mode);
        br_limit = false;
    }
    else if (name == "!paint")
    {
        double hit[3] = {};
        MatIDStamp stamp;
        int value;
        args >> painting >> value >> hit[0] >> hit[1] >> br_radius >> brush_shape >> stamp.z_lim >> stamp.z;
        (painting == 2 ? active_material : active_elev) = value;
        stamp.r = br_radius;
        stamp.hit = hit;
        g_painted_patches.clear();
        URDO_Open();
        QueryTerrain(terrain, hit[0], hit[1], br_radius * 1.5, 0x00, MatIDStamp::SetMatCB, &stamp);
        URDO_Close();
        painting = 0;
    }
    else if (name == "!elevate")
    {
        int mode, height;
        double slope;
        bool overwrite;
        args >> mode >> slope >> height >> overwrite;
        ApplyAutoMatElev(mode, slope, height, overwrite);
    }
    else if (name == "!clear_elevation") ClearMatElev();
    else if (name == "!texture")
    {
        int mode, low, high, material;
        double slope;
        args >> mode >> slope >> low >> high >> material;
        ApplyAutoTexture(mode, slope, low, high, material, true);
    }
    else if (name == "!raise")
    {
        int by;
        bool limit;
        args >> by >> limit >> probe_z;
        TranslateMap(by, limit);
    }
    else if (name == "!mesh")
    {
        std::string file;
        double at[3], nrm[3];
        args >> file >> at[0] >> at[1] >> at[2] >> nrm[0] >> nrm[1] >> nrm[2];
        for (active_mesh = GetFirstMesh(world); active_mesh; active_mesh = GetNextMesh(active_mesh))
        {
            char mesh_name[256];
            GetMeshName(active_mesh, mesh_name, 256);
            if (file == mesh_name) break;
        }
        MeshPrefs* mp = (MeshPrefs*)GetMeshCookie(active_mesh);
        args >> mp->scale_val[0] >> mp->scale_val[1] >> mp->scale_val[2];
        args >> mp->scale_rnd[0] >> mp->scale_rnd[1] >> mp->scale_rnd[2];
        args >> mp->rotate_locZ_val >> mp->rotate_locZ_rnd;
        args >> mp->rotate_XY_val[0] >> mp->rotate_XY_val[1] >> mp->rotate_XY_rnd[0] >> mp->rotate_XY_rnd[1];
        args >> mp->rotate_align >> mp->height;
        place_mesh(at[0], at[1], at[2], nrm);
    }
    else if (name == "!sprite")
    {
        std::string file;
        double at[3];
        args >> file >> at[0] >> at[1] >> at[2];
        ActivateSpriteTarget(file.c_str());
        SpritePrefs* sp = (SpritePrefs*)GetSpriteCookie(active_sprite);
        args >> sp->rand_anim >> sp->rand_frame >> sp->rand_yaw >> sp->height;
        place_sprite(at[0], at[1], at[2]);
    }
    else if (name == "!item")
    {
        int index;
        double x, y, z;
        args >> index >> x >> y >> z;
        place_item(x, y, z, index);
    }
    else if (name == "!theme") { int i; args >> i; apply_theme(i); }
    else if (name == "!row") { std::string what; args >> what; material_row(what, args); }
    else if (name == "!glyph")
    {
        int id, row, col;
        GlyphId glyph;
        args >> id >> row >> col >> glyph;
        URDO_Material(id);
        MaterialGridSetGlyphId(id, row, col, glyph);
        MaterialGridCommit(id);
    }
    else if (name == "!undo") { int depth; args >> depth; URDO_Undo(depth); }
    else if (name == "!undo_all") while (URDO_CanUndo()) URDO_Undo(0);
    else if (name == "!redo_all") while (URDO_CanRedo()) URDO_Redo(0);
    else if (name == "!new") New();
    else
    {
        fprintf(stderr, "unknown: %s\n", line.c_str());
        exit(1);
    }
}

// "<script>/<map>: <FNV-1a> <size>" for each map that the script has saved.
static void write_hashes(const std::string& out)
{
    std::vector<std::filesystem::path> maps;
    for (const auto& entry : std::filesystem::directory_iterator(out))
        if (entry.path().extension() == ".a3d")
            maps.push_back(entry.path());
    std::sort(maps.begin(), maps.end());
    FILE* file = fopen((out + "/maps.txt").c_str(), "wb");
    for (const auto& map : maps)
    {
        std::ifstream stream(map, std::ios::binary);
        std::string data{ std::istreambuf_iterator<char>(stream), {} };
        uint64_t hash = 0xcbf29ce484222325ull;
        for (unsigned char byte : data)
            hash = (hash ^ byte) * 0x100000001b3ull;
        const std::string script = std::filesystem::path(out).filename().string();
        fprintf(file, "%s/%s: %016llx %zu\n", script.c_str(), map.filename().string().c_str(),
            (unsigned long long)hash, data.size());
    }
    fclose(file);
}

static std::string out;

static void finish()
{
    write_hashes(out);
    fflush(stdout);
    _exit(0);
}

int main(int argc, char** argv)
{
    setvbuf(stdout, nullptr, _IOFBF, 1 << 16);
    out = argv[1];
    std::string test_script;
    g_mcp_mode = g_batch_mode = true;
    strcpy(base_path, "./");
    freopen((out + "/start.txt").c_str(), "wb", stdout);
    my_init(nullptr);
    // One process for each script, so that they do not depend on each other.
    std::ifstream script(argv[2]);
    freopen((out + "/out.txt").c_str(), "wb", stdout);
    fast_srand(1);
    ImGui::GetIO().DisplaySize = ImVec2(800, 600);
    std::string line;
    while (std::getline(script, line))
    {
        while (!line.empty() && line.back() == '\r') line.pop_back();
        if (line.empty() || line[0] == '#') continue;
        for (size_t at; (at = line.find("$OUT")) != std::string::npos;)
            line.replace(at, 4, out);
        for (size_t at; (at = line.find("$ASSETS")) != std::string::npos;)
            line.replace(at, 7, "./assets");
        if (line[0] == '!' && line != "!test_script" && test_script.empty()) run(line);
        // The rest is for --test-script, which reads a file and then exits.
        else if (line == "!test_script" || !test_script.empty()) test_script += line + '\n';
        else ProcessMCPCommand((line + '\n').data());
    }
    if (!test_script.empty())
    {
        const std::string path = out + "/script.txt";
        std::ofstream(path) << test_script;
        atexit(finish);
        RunTestScript(path.c_str());
    }
    finish();
}
