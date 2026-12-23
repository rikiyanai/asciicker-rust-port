// What the recorders of the interface share. See record_ui.cpp.

#pragma once

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <string>
#include <vector>

#include "render.h"
#include "sprite.h"

inline std::string assets;
inline std::string output;

[[noreturn]] inline void fail(const std::string& message)
{
    fprintf(stderr, "record_ui: %s\n", message.c_str());
    exit(1);
}

inline AnsiCell pattern(int x, int y)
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

inline Sprite* load_sprite(const std::string& name)
{
    Sprite* sprite = LoadSprite((assets + "/sprites/" + name).c_str(), name.c_str());
    if (!sprite) fail("cannot load " + name);
    return sprite;
}

static const int SIZES[4][2] = { { 45, 36 }, { 106, 76 }, { 160, 90 }, { 240, 135 } };

void record_hud();
void record_items();
void record_minimap(const char* map);
