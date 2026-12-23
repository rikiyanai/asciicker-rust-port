// Records what the interface of the C++ CP437 runtime draws, for the tests that compare
// the port with it. Run by record_ui.sh, which also builds it.
//
// Usage: record_ui ASSETS_DIR OUTPUT_DIR
//
// Every case draws on the same pattern and is written as a line with its name, the size
// of the grid and the number of cells that differ from the pattern, followed by those
// cells: x and y as two bytes each, fg, bk, gl, spare.

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <string>
#include <vector>

#include "render.h"
#include "font1.h"
#include "sprite.h"

char base_path[1024] = "./";

#ifdef _WIN32
extern "C" int no_printf_count(int) { return 0; }
extern "C" { int (*__imp__set_printf_count_output)(int) = no_printf_count; }
#endif

static std::string assets;
static std::string output;

[[noreturn]] static void fail(const std::string& message)
{
    fprintf(stderr, "record_ui: %s\n", message.c_str());
    exit(1);
}

static AnsiCell pattern(int x, int y)
{
    return {
        (uint8_t)(16 + (x * 7 + y * 13) % 216),
        (uint8_t)(16 + (x * 5 + y * 11 + 100) % 216),
        (uint8_t)(x * 3 + y * 17),
        0,
    };
}

struct Grid
{
    int width, height;
    std::vector<AnsiCell> cells;

    Grid(int width, int height) : width(width), height(height)
    {
        for (int y = 0; y < height; y++)
            for (int x = 0; x < width; x++)
                cells.push_back(pattern(x, y));
    }
};

struct Recording
{
    std::ofstream file;

    explicit Recording(const char* name) : file(output + "/" + name + ".cells", std::ios::binary)
    {
        if (!file) fail(std::string("cannot write ") + name);
    }

    void add(const std::string& name, const Grid& grid)
    {
        std::string changes;
        int count = 0;
        for (int y = 0; y < grid.height; y++)
            for (int x = 0; x < grid.width; x++)
            {
                AnsiCell now = grid.cells[y * grid.width + x], before = pattern(x, y);
                if (memcmp(&now, &before, 4) == 0) continue;
                const uint8_t bytes[8] = { (uint8_t)x, (uint8_t)(x >> 8), (uint8_t)y, (uint8_t)(y >> 8),
                    now.fg, now.bk, now.gl, now.spare };
                changes.append((const char*)bytes, 8);
                count++;
            }
        file << name << ' ' << grid.width << ' ' << grid.height << ' ' << count << '\n' << changes;
    }
};

static Sprite* load_sprite(const std::string& name)
{
    Sprite* sprite = LoadSprite((assets + "/sprites/" + name).c_str(), name.c_str());
    if (!sprite) fail("cannot load " + name);
    return sprite;
}

static const int SIZES[4][2] = { { 45, 36 }, { 106, 76 }, { 160, 90 }, { 240, 135 } };

static void record_blits()
{
    Recording out("blit");
    Sprite::Frame* inventory = load_sprite("inventory.xp")->atlas;
    Sprite::Frame* buttons = load_sprite("character.xp")->atlas;
    auto add = [&](const char* name, Sprite::Frame* frame, int x, int y, const int* clip,
                   bool src_clip, AnsiCell* bk, int dither) {
        Grid grid(45, 36);
        SetSpriteDither(dither);
        BlitSprite(grid.cells.data(), grid.width, grid.height, frame, x, y, clip, src_clip, bk);
        SetSpriteDither(0);
        out.add(name, grid);
    };
    AnsiCell brown = { 16, 136, 249, 0 };
    const int inner[4] = { 5, 3, 20, 12 }, beyond[4] = { -3, -2, 60, 50 }, empty[4] = { 9, 9, 9, 12 };
    const int target[4] = { 10, 8, 30, 20 };
    add("plain", inventory, 3, 1, nullptr, true, nullptr, 0);
    add("lower_left", inventory, -7, -5, nullptr, true, nullptr, 0);
    add("upper_right", inventory, 30, 20, nullptr, true, nullptr, 0);
    add("outside", inventory, 45, 36, nullptr, true, nullptr, 0);
    add("source", inventory, 11, 9, inner, true, nullptr, 0);
    add("source_beyond", inventory, 4, 2, beyond, true, nullptr, 0);
    add("source_empty", inventory, 4, 2, empty, true, nullptr, 0);
    add("target", inventory, 3, 1, target, false, nullptr, 0);
    add("target_edge", inventory, 15, 12, target, false, &brown, 0);
    add("button_0", buttons, 2, 3, nullptr, true, nullptr, 0);
    add("button_1", buttons + 1, 2, 3, nullptr, true, &brown, 0);
    for (int dither = 1; dither <= 9; dither++)
        add(("dither_" + std::to_string(dither)).c_str(), inventory, 3, 1, nullptr, true, &brown, dither);
}

static void record_font()
{
    Recording out("font");
    LoadFont1();
    std::string all;
    for (int c = 1; c < 128; c++)
    {
        all += (char)c;
        if (c % 32 == 31) all += '\n';
    }
    const std::string texts[] = { "ABCDEFGHIJKLM\nNOPQRSTUVWXYZ\n0123456789 .?\n\1\2\3\4\5", all, "NEW GAME" };
    for (auto [width, height] : SIZES)
        for (int skin = 0; skin < 3; skin++)
            for (int i = 0; i < 3; i++)
            {
                Grid grid(width, height);
                AnsiCell* cells = grid.cells.data();
                SetSpriteDither(i == 1 ? 4 : 0);
                Font1Paint(cells, width, height, 2 - 5 * skin, height - 15, texts[i].c_str(), skin, i == 2);
                Font1UnderLine(cells, width, height, 3, 4, 7 + 9 * skin, skin);
                SetSpriteDither(0);
                int w, h;
                Font1Size(texts[i].c_str(), &w, &h);
                char name[64];
                snprintf(name, sizeof name, "%d_%d_%d_%d", skin, i, w, h);
                out.add(name, grid);
            }
}

int main(int argc, char** argv)
{
    if (argc != 3) fail("usage: record_ui ASSETS_DIR OUTPUT_DIR");
    assets = argv[1];
    output = argv[2];
    // LoadFont1 looks in assets/sprites below base_path.
    snprintf(base_path, sizeof base_path, "%s/../", argv[1]);
    record_blits();
    record_font();
}
