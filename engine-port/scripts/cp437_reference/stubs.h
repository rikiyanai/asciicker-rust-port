// What the engines expect from the rest of the game. Included once, after their headers.
#pragma once

static uint64_t now = 0;
uint64_t a3dGetTime() { return now; }

Terrain* terrain = nullptr;
World* world = nullptr;
char base_path[1024] = "./";
Material mat[256];
void* GetMaterialArr() { return mat; }
Sprite* keyb_sprite[5] = {};
Sprite* caps_sprite[3] = {};
void LoadGamePad() {}
void FreeGamePad() {}
int LoadMainMenuSprites(const char*) { return 0; }
void FreeMainMenuSprites() {}
Item* CreateItem() { return (Item*)calloc(1, sizeof(Item)); }
void DestroyItem(Item* item) { free(item); }
void AudioWalk(int, int, int, int) {}
void AudioJump(int, int) {}
#ifndef NUMABE
// Glyphs outside of code page 437 by cell.
#include <map>
static std::map<int, uint32_t> extended_glyphs;
extern "C" void NativeRenderGlyphSidecarWrite(int x, int y, int width, int, uint32_t id) { extended_glyphs[y * width + x] = id; }
#endif
#ifdef NUMABE
bool ObserveRenderEnabled() { return false; }
#endif
#ifdef _WIN32
extern "C" int no_printf_count(int) { return 0; }
extern "C" { int (*__imp__set_printf_count_output)(int) = no_printf_count; }
#endif
