// Needs MatCell and a function `fail` that ends the program.
#include <cstdint>
#include <cstring>
#include <fstream>
#include <iterator>
#include <set>
#include <string>

// Copy the map to `copy` without its items, which need the inventory of the game and are not
// drawn. numabe refuses them in maps as old as that of the port. Returns the names of its sprites.
static std::set<std::string> copy_without_items(const std::string& map, const std::string& copy)
{
    std::ifstream file(map, std::ios::binary);
    std::string in((std::istreambuf_iterator<char>(file)), std::istreambuf_iterator<char>());
    if (in.size() < 16) fail("cannot read " + map);
    size_t at = 8;
    auto read = [&] {
        int32_t value;
        if (at + 4 > in.size()) fail("the map ends early");
        memcpy(&value, &in[at], 4);
        at += 4;
        return value;
    };

    const int patches = read();
    at = 16 + (size_t)patches * 188 + 256 * sizeof(MatCell) * 64;
    const size_t world_start = at;
    int version = read(), count = version;
    if (version < 0) { version = -version; count = read(); }
    else version = 0;

    std::set<std::string> sprites;
    std::string kept;
    int kept_count = 0;
    const int story = version > 0 ? 4 : 0;
    for (int i = 0; i < count; i++)
    {
        const size_t start = at;
        const int kind = read();
        if (kind == -2) // item
        {
            at += (version >= 3 ? 16 : 8) + 16 + 4 + story;
            continue;
        }
        if (kind >= 0) // mesh with a name of this length
        {
            at += kind;
            const int length = read();
            at += length + 128 + 4 + story;
        }
        else // sprite
        {
            const int length = read();
            sprites.insert(in.substr(at, length));
            at += length + 12 + 4 + 4 + 4 + 16 + 4 + story;
        }
        if (at > in.size()) fail("the map ends early");
        kept += in.substr(start, at - start);
        kept_count++;
    }
    const int32_t header[2] = { -version, kept_count };
    std::ofstream out(copy, std::ios::binary);
    if (!out) fail("cannot write " + copy);
    out.write(in.data(), world_start);
    out.write((const char*)header, sizeof header);
    out << kept << in.substr(at);
    return sprites;
}
