// Draws the views of tests/golden/classic_views/views.txt with the engine in engine/, for
// tests/classic_view.rs. Built by record_views.sh.
//
// Usage: record VIEWS SPRITE_MAP OUT_FILE (from the root of the runtime's repository)
//
// Writes glyph, foreground and background of every cell of all views, one after the other.
// SPRITE_MAP is the map that the views call "sprites". Everything is set as in ClassicRender of
// numabe/apps/game-classic/web_classic_main.cpp, but there is no minimap and the clock stands.

#define main record_map_frames_main
#include "record_map_frames.cpp"
#undef main

#include <set>

static void load_sprites(const std::string& folder)
{
    static std::set<std::string> known;
    for (const auto& file : std::filesystem::directory_iterator(folder))
    {
        const std::string name = file.path().filename().string();
        if (file.path().extension() == ".xp" && known.insert(name).second)
            LoadSprite((folder + "/" + name).c_str(), name.c_str());
    }
}

int main(int argc, char** argv)
{
    if (argc != 4) fail("usage: record VIEWS SPRITE_MAP OUT_FILE");
    load_sprites("assets/sprites");
    // The editor offers these too.
    load_sprites("numabe/assets/sprites");
    scratch = std::filesystem::temp_directory_path().string();

    std::ifstream views(argv[1]);
    if (!views) fail(std::string("cannot read ") + argv[1]);
    std::ofstream out(argv[3], std::ios::binary);
    std::string loaded;
    Renderer* renderer = nullptr;
    now = 0;
    for (std::string line; std::getline(views, line);)
    {
        if (line.empty() || line[0] == '#') continue;
        std::istringstream row(line);
        std::string map;
        float pos[3], yaw, zoom;
        int perspective, width, height;
        row >> map >> pos[0] >> pos[1] >> pos[2] >> yaw >> zoom >> perspective >> width >> height;
        if (!row) fail("bad view: " + line);
        if (map != loaded)
        {
            if (renderer) DeleteRenderer(renderer);
            load_map(map == "sprites" ? argv[2] : map, true);
            renderer = CreateRenderer(now);
            loaded = map;
        }
        float light[4] = { .5f, 0, .5f, .5f };
        int shift[2] = { 0, 0 };
        std::vector<AnsiCell> cells(width * height);
        Render(renderer, now, terrain, world, WATER_LEVEL, zoom, yaw, pos, light, width, height,
               cells.data(), nullptr, shift, perspective != 0, nullptr, nullptr);
        for (const AnsiCell& cell : cells) out.put(cell.gl).put(cell.fg).put(cell.bk);
    }
    if (!out.flush()) fail(std::string("cannot write ") + argv[3]);
    return 0;
}
