// Records the menus, the talk box, the on-screen keyboard and the gamepad screen of the
// C++ CP437 runtime. Run by record_menu.sh, which also builds it.
//
// Usage: record_menu ASSETS_DIR OUTPUT_DIR
//
// Pictures are written as in record_ui.cpp. The files *.txt hold one step per line: what
// happened, " = " and the state after it. Steps are random but always the same.

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <string>
#include <vector>

// The tools of the menu must not start.
#define system(command) 0
#include "mainmenu.cpp"
#include "gamepad.cpp"
#include "game_input.h"
#include "game_menu_ui.h"
#include "menu.h"
#include "talkbox.h"

char base_path[1024] = "./";
extern Sprite* keyb_sprite[5];
extern Sprite* caps_sprite[3];

#ifdef _WIN32
extern "C" int no_printf_count(int) { return 0; }
extern "C" { int (*__imp__set_printf_count_output)(int) = no_printf_count; }
#endif

// What the menus ask of the rest of the game.
static bool is_fullscreen;
bool NextGLFont() { return true; }
bool PrevGLFont() { return true; }
void ToggleFullscreen(Game*) { is_fullscreen = !is_fullscreen; }
bool IsFullscreen(Game*) { return is_fullscreen; }
void exit_handler(int) {}
void AudioMute(bool) {}
void WriteConf(Game*) {}
void WriteConf(GameSession&, UiState&) {}
bool EnsureNormalGameAuthoritativeSession(const char*, const char*) { return false; }
void ResolveRequestedA3dPath(char* path, size_t, const char*) { path[0] = 0; }
void AsciickerProductInstallV1() {}

static std::string output;

[[noreturn]] static void fail(const std::string& message)
{
    fprintf(stderr, "record_menu: %s\n", message.c_str());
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

struct Steps
{
    std::ofstream file;

    explicit Steps(const char* name) : file(output + "/" + name + ".txt", std::ios::binary)
    {
        if (!file) fail(std::string("cannot write ") + name);
    }
};

static uint32_t random_state = 1;

/// 0 to `end` - 1.
static int pick(int end)
{
    random_state = random_state * 1664525u + 1013904223u;
    return (int)((random_state >> 16) % end);
}

static std::string hex(const uint8_t* bytes, int count)
{
    std::string text;
    char digits[3];
    for (int i = 0; i < count; i++)
    {
        snprintf(digits, sizeof digits, "%02x", bytes[i]);
        text += digits;
    }
    return text.empty() ? "-" : text;
}

static const int SIZES[4][2] = { { 45, 36 }, { 106, 76 }, { 160, 90 }, { 240, 135 } };

// Talk box ---------------------------------------------------------------------------

static TalkBox empty_box()
{
    TalkBox box;
    memset(&box, 0, sizeof box);
    box.max_width = 33;
    box.max_height = 7;
    int pos[2];
    box.Reflow(box.size, pos);
    box.cursor_xy[0] = pos[0];
    box.cursor_xy[1] = pos[1];
    return box;
}

static const char* const TEXTS[] = {
    "",
    "a",
    "Hello, world",
    "word by word it goes on until the line is full and then it goes on below",
    "averyveryverylongwordthatdoesnotfitintoasinglelineofthebox and more",
    "one\ntwo\n\nfour",
    "line of exactly thirty-two chars line of exactly thirty-two chars",
    "\\\\not a script",
    "\\",
    "\\ak.say(\"hi\\x41\\u{1F}\\n\"); // done",
    "\\let a=0x1F+0b10+017+1.5e-3; for(;;) f [a] (b) /* c * / d */",
    "\\`a${b}c$d\\u0041` 'q\\'' \"open\nif(x) while (y) foo\n (z)",
    "\\function akPrint(ak){return typeof NaN}#@ undefined1 Uint8Array.x .5.6",
};

static void record_talk_box()
{
    Recording out("talk_box");
    const int spots[][2] = { { 30, 12 }, { 3, 20 }, { 44, -3 }, { 20, 33 }, { -30, 9 } };
    for (int text = 0; text < (int)(sizeof TEXTS / sizeof *TEXTS); text++)
        for (int spot = 0; spot < 5; spot++)
        {
            TalkBox box = empty_box();
            for (const char* c = TEXTS[text]; *c; c++) box.Input(*c);
            for (int i = 0; i < spot * 3; i++) box.MoveCursorX(-1);
            Grid grid(45, 36);
            box.Paint(grid.cells.data(), 45, 36, spots[spot][0], spots[spot][1], spot % 2 == 0,
                spot == 1 ? "somebody" : spot == 3 ? "a name that is longer than the text of the box" : nullptr);
            out.add(std::to_string(text) + "_" + std::to_string(spot), grid);
        }

    // What others say.
    for (int lines = 5; lines < 7; lines++)
    {
        std::string text;
        for (int i = 0; i < lines; i++) text += "line " + std::to_string(i) + "\n";
        TalkBox box = empty_box();
        box.max_height = 0;
        memcpy(box.buf, text.data(), text.size());
        box.len = box.cursor_pos = (int)text.size();
        int pos[2];
        box.Reflow(box.size, pos);
        if (box.size[1] > 7) box.size[1] = 7;
        Grid grid(45, 36);
        box.Paint(grid.cells.data(), 45, 36, 22, 10, false, "speaker");
        out.add("lines_" + std::to_string(lines), grid);
    }
}

static void record_talk_steps()
{
    Steps out("talk_box");
    TalkBox box = empty_box();
    const char chars[] = "aaabcdefgh    \n\\(";
    for (int step = 0; step < 4000; step++)
    {
        int op = pick(step % 1000 < 600 ? 14 : 24);
        int input = 0;
        if (op < 10) input = chars[pick(sizeof chars - 1)];
        if (op == 12 || op >= 22) input = 8;
        if (op == 13) input = 127;
        if (input == 8 || input == 127)
        {
            // C++ breaks when the text needs an eighth line after deleting.
            TalkBox after = box;
            after.max_height = 0;
            after.Input(input);
            if (after.size[1] > 7) continue;
        }
        bool done = true;
        if (input) done = box.Input(input);
        else switch (op)
        {
            case 10: case 14: box.MoveCursorX(-1); op = 10; break;
            case 11: case 15: box.MoveCursorX(+1); op = 11; break;
            case 16: box.MoveCursorY(-1); break;
            case 17: box.MoveCursorY(+1); break;
            case 18: box.MoveCursorHome(); break;
            case 19: box.MoveCursorEnd(); break;
            case 20: box.MoveCursorHead(); break;
            case 21: box.MoveCursorTail(); break;
        }
        out.file << (input ? "input " : "move ") << (input ? input : op) << " = " << done << ' ' << box.cursor_pos << ' '
            << box.cursor_xy[0] << ' ' << box.cursor_xy[1] << ' ' << box.size[0] << ' ' << box.size[1] << ' '
            << (input ? hex((uint8_t*)box.buf, box.len) : "") << '\n';
    }
}

// On-screen keyboard -----------------------------------------------------------------

static Sprite* load_sprite(const std::string& name)
{
    Sprite* sprite = LoadSprite((std::string(base_path) + "assets/sprites/" + name).c_str(), name.c_str());
    if (!sprite) fail("cannot load " + name);
    return sprite;
}

static void record_keyboard()
{
    const char* sprites[] = { "keyb-07.xp", "keyb-09.xp", "keyb-11.xp", "keyb-13.xp", "keyb-15.xp" };
    const char* caps[] = { "keyb-caps-a.xp", "keyb-caps-b.xp", "keyb-caps-c.xp" };
    for (int i = 0; i < 5; i++) keyb_sprite[i] = load_sprite(sprites[i]);
    for (int i = 0; i < 3; i++) caps_sprite[i] = load_sprite(caps[i]);

    const int widths[] = { 45, 73, 74, 84, 95, 106, 116, 127, 137, 148, 160, 240 };
    {
        Recording out("keyboard");
        for (int width : widths)
            for (int plane = 0; plane < 3; plane++)
            {
                Keyb k;
                k.plane = plane;
                k.sect = plane;
                k.dir = width % 11;
                uint8_t key[32] = { 0 };
                for (int cap : { (int)A3D_W, (int)A3D_ENTER, (int)A3D_LSHIFT, (int)A3D_5 })
                    key[cap >> 3] |= 1 << (cap & 7);
                Grid grid(width, 40);
                k.Paint(grid.cells.data(), width, 40, plane * 6, key, plane != 0);
                out.add(std::to_string(plane) + "_" + std::to_string(k.dir), grid);
            }
    }
    // Which key is at a cell: the glyph is what it types.
    Recording out("keyboard_keys");
    for (int width : widths)
        for (int plane = 0; plane < (width == 45 ? 3 : 1); plane++)
        {
            Keyb k;
            k.plane = plane;
            Grid grid(width, 40);
            for (int y = 0; y < 40; y++)
                for (int x = 0; x < width; x++)
                {
                    char ch;
                    if (k.GetCap(x, y, width, 40, &ch, false) >= 0)
                        grid.cells[y * width + x] = { 0, 0, (uint8_t)ch, 1 };
                }
            out.add(std::to_string(plane) + "_" + std::to_string(k.Height(width, 40)), grid);
        }
}

// Main menu --------------------------------------------------------------------------

static void choose(std::initializer_list<int> selections)
{
    mainmenu_context.Init();
    mainmenu_context.menu_depth = (int)selections.size() - 1;
    int depth = 0;
    for (int selection : selections) mainmenu_context.menu_stack[depth++] = selection;
}

static void record_main_menu()
{
    static const std::initializer_list<int> menus[] = { { 1 }, { 2, 2 }, { 3, -1 }, { 4, 0 }, { 6, 1 } };
    {
        // The whole screen at several sizes.
        Recording out("main_menu_screen");
        for (auto [width, height] : { std::pair(45, 36), std::pair(106, 60), std::pair(60, 120), std::pair(240, 90) })
        {
            choose({ 0 });
            game_loading = 0;
            mainmenu_dither = 0;
            Grid grid(width, height);
            MainMenu_Render(game, 0, grid.cells.data(), width, height);
            out.add("menu", grid);
        }
        for (int iter : { 0, 4, 5, 37, 94, 95, 100 })
        {
            // In this state it rebuilds the world, which is only a stub here, and then
            // shows how many of its patches are done.
            game_loading = 1;
            mainmenu_context.Init();
            mainmenu_context.progress = 1;
            mainmenu_context.patch_num = 100;
            mainmenu_context.patch_iter = iter;
            Grid grid(45, 36);
            MainMenu_Render(game, 0, grid.cells.data(), 45, 36);
            out.add("loading_" + std::to_string(iter), grid);
        }
        game_loading = 0;
    }
    Recording out("main_menu");
    for (auto [width, height] : SIZES)
        for (int menu = 0; menu < 5; menu++)
            for (int scroll : { 0, 7 })
            {
                show_continue = true;
                is_fullscreen = menu % 2;
                game->session.perspective = scroll == 0;
                game->session.mute = scroll != 0;
                choose(menus[menu]);
                mainmenu_context.menu_scroll = mainmenu_context.menu_smooth_scroll = scroll;
                Grid grid(width, height);
                int dither = (menu * 3 + scroll) % 10;
                SetSpriteDither(dither);
                mainmenu_context.Paint(grid.cells.data(), width, height);
                SetSpriteDither(0);
                out.add(std::to_string(menu) + "_" + std::to_string(scroll) + "_" + std::to_string(dither), grid);
            }
}

struct Event
{
    int kind, a, b, c;
};

/// Somewhere on the screen, mostly where the items are.
static Event pointer(int width, int height)
{
    static int x, y;
    if (pick(3)) { x = width - 2 - pick(24); y = pick(height); }
    else y = std::min(height - 1, std::max(0, y + pick(7) - 3));
    return { 0, 0, x, y };
}

static Event random_event(int width, int height)
{
    static const int keys[] = { A3D_UP, A3D_DOWN, A3D_DOWN, A3D_LEFT, A3D_RIGHT, A3D_ENTER, A3D_ESCAPE, A3D_BACKSPACE };
    Event e = pointer(width, height);
    static bool mouse, touch;
    int kind = pick(12);
    if (kind < 4) return { 'k', pick(8), 0, 0 };
    if (kind < 6)
    {
        static const int buttons[] = { 0, 6, 11, 12, 13, 14, 1, 9 };
        return { 'p', buttons[pick(8)], pick(4) != 0, 0 };
    }
    if (kind < 7) return { 'w', pick(2), 0, 0 };
    if (kind < 9)
    {
        e.kind = 'm';
        e.a = mouse ? 1 + pick(2) : 0;
        mouse = e.a != 2;
        return e;
    }
    e.kind = 't';
    e.a = touch ? 1 + pick(3) : 0;
    touch = e.a < 2;
    return e;
}

static const int MENU_KEYS[] = { A3D_UP, A3D_DOWN, A3D_DOWN, A3D_LEFT, A3D_RIGHT, A3D_ENTER, A3D_ESCAPE, A3D_BACKSPACE };
static const char* const KEY_NAMES[] = { "up", "down", "down", "left", "right", "enter", "escape", "backspace" };
static const GAME_MOUSE MOUSE[] = { MOUSE_LEFT_BUT_DOWN, MOUSE_MOVE, MOUSE_LEFT_BUT_UP };
static const GAME_TOUCH TOUCH[] = { TOUCH_BEGIN, TOUCH_MOVE, TOUCH_END, TOUCH_CANCEL };

static std::string text_of(Event e)
{
    switch (e.kind)
    {
        case 'k': return std::string("key ") + KEY_NAMES[e.a];
        case 'p': return "pad " + std::to_string(e.a) + " " + std::to_string(e.b);
        case 'w': return "wheel " + std::to_string(e.a);
        default:
            return (e.kind == 'm' ? "mouse " : "touch ") + std::to_string(e.a) + " " + std::to_string(e.b) + " " + std::to_string(e.c);
    }
}

static void record_main_menu_steps()
{
    Steps out("main_menu");
    const int width = 45, height = 36;
    choose({ 0 });
    mainmenu_context.OnSize(width, height, 1, 1);
    mainmenu_context.render_size[0] = width;
    mainmenu_context.render_size[1] = height;
    show_continue = true;
    game_loading = 1; // CONTINUE does nothing but Init.
    is_fullscreen = game->session.perspective = game->session.blood = game->session.mute = false;
    for (int step = 0; step < 6000; step++)
    {
        Event e = random_event(width, height);
        mainmenu_dither = 0;
        game_loading = 0;
        const int y = height - 1 - e.c;
        switch (e.kind)
        {
            case 'k':
                if (MENU_KEYS[e.a] == A3D_ENTER) mainmenu_context.OnKeyb(KEYB_CHAR, '\n');
                else if (MENU_KEYS[e.a] == A3D_BACKSPACE) mainmenu_context.OnKeyb(KEYB_CHAR, 8);
                else mainmenu_context.OnKeyb(KEYB_DOWN, MENU_KEYS[e.a]);
                break;
            case 'p': mainmenu_context.OnPadButton(e.a, e.b); break;
            case 'w': mainmenu_context.OnMouse(e.a ? MOUSE_WHEEL_UP : MOUSE_WHEEL_DOWN, 0, 0); break;
            case 'm': mainmenu_context.OnMouse(MOUSE[e.a], e.b, y); break;
            case 't': mainmenu_context.OnTouch(TOUCH[e.a], 1, e.b, y); break;
        }
        const bool changed = mainmenu_dither != 0;
        Grid grid(width, height);
        mainmenu_context.Paint(grid.cells.data(), width, height);
        const MainMenuContext& m = mainmenu_context;
        out.file << text_of(e) << " = " << m.menu_depth;
        for (int d = 0; d <= m.menu_depth; d++) out.file << ' ' << m.menu_stack[d];
        out.file << " | " << m.menu_scroll << ' ' << m.menu_smooth_scroll << ' ' << is_fullscreen << game->session.perspective
            << game->session.blood << game->session.mute << ' ' << changed << '\n';
        show_gamepad = false;
    }
}

// Menu in the game -------------------------------------------------------------------

static void record_game_menu()
{
    static const std::initializer_list<int> menus[] = { { 0 }, { 0, 3 }, { 2, -1 }, { 2, 2, 0 }, { 4, 1 } };
    {
        Recording out("game_menu");
        for (auto [width, height] : SIZES)
            for (int menu = 0; menu < 5; menu++)
            {
                game->ui.menu_depth = (int)menus[menu].size() - 1;
                int depth = 0;
                for (int selection : menus[menu]) game->ui.menu_stack[depth++] = selection;
                is_fullscreen = menu % 2;
                game->session.perspective = width > 100;
                game->session.mobile_controls = width > 100;
                Grid grid(width, height);
                game->PaintMenu(grid.cells.data(), width, height);
                out.add(std::to_string(menu), grid);
            }
    }
    Steps out("game_menu");
    const int width = 60, height = 60;
    game->input.size[0] = game->session.render_size[0] = width;
    game->input.size[1] = game->session.render_size[1] = height;
    game->session.font_size[0] = game->session.font_size[1] = 1;
    game->session.mobile_controls = true;
    is_fullscreen = game->session.perspective = game->session.blood = game->session.mute = false;
    UiState& ui = game->ui;
    ui.menu_depth = -1;
    for (int step = 0; step < 6000; step++)
    {
        if (ui.menu_depth < 0)
        {
            int method = pick(2);
            ui.menu_down = 0;
            game->OpenMenu(method);
            out.file << "open " << method << " = 0 " << ui.menu_stack[0] << " | -\n";
        }
        Event e = random_event(width, height);
        if (e.kind == 'w') continue;
        const int y = height - 1 - e.c;
        switch (e.kind)
        {
            case 'k':
                if (MENU_KEYS[e.a] == A3D_ENTER) game->MenuKeyb(KEYB_CHAR, '\n');
                else if (MENU_KEYS[e.a] == A3D_BACKSPACE) game->MenuKeyb(KEYB_CHAR, 8);
                else game->MenuKeyb(KEYB_DOWN, MENU_KEYS[e.a]);
                break;
            case 'p': game->MenuPadButton(e.a, e.b); break;
            case 'm': game->MenuMouse(MOUSE[e.a], e.b, y); break;
            case 't': game->MenuTouch(TOUCH[e.a], 1, e.b, y); break;
        }
        out.file << text_of(e) << " = " << ui.menu_depth;
        for (int d = 0; d <= ui.menu_depth; d++) out.file << ' ' << ui.menu_stack[d];
        out.file << " | " << is_fullscreen << game->session.perspective << game->session.blood << game->session.mute
            << ui.main_menu << ui.show_gamepad << '\n';
        ui.main_menu = ui.show_gamepad = false;
    }
}

// Gamepad screen ---------------------------------------------------------------------

static bool pad_closed;
static void on_pad_closed(void*) { pad_closed = true; }

static void connect(int axes, int buttons)
{
    uint8_t mapping[256];
    memset(mapping, 0xFF, sizeof mapping);
    for (int a = 0; a < axes && a < 6; a++)
    {
        mapping[2 * a] = a < 4 ? a | 0x40 : 0xFF;
        mapping[2 * a + 1] = a;
    }
    for (int b = 0; b < buttons && b < 15; b++) mapping[2 * axes + b] = b | 0x80;
    DisconnectGamePad();
    ConnectGamePad("pad", axes, buttons, mapping);
    GamePadOpen(on_pad_closed, nullptr);
}

/// Moves everything a little, so that the picture shows it.
static std::string press(int seed)
{
    std::string text;
    uint32_t out[4];
    for (int a = 0; a < gamepad_axes; a++)
    {
        int v = ((seed * 7919 + a * 15013) % 65535) - 32767;
        UpdateGamePadAxis(a, v, out);
    }
    for (int b = 0; b < gamepad_buttons; b++) UpdateGamePadButton(b, (seed * 3571 + b * 9973) % 32768, out);
    return text;
}

static std::string pad_state()
{
    std::string text = hex(gamepad_mapping, 2 * gamepad_axes + gamepad_buttons);
    text += " " + std::to_string(gamepad_keyb_focus) + " " + std::to_string(gamepad_keyb_edit) + " " + std::to_string(gamepad_assembly);
    text += " " + std::to_string(gamepad_contact) + " ";
    text += gamepad_contact < 0 ? "-" : std::to_string(gamepad_contact_output) + "," + std::to_string(gamepad_contact_ui);
    text += pad_closed ? " closed" : " open";
    pad_closed = false;
    return text;
}

static void record_gamepad()
{
    LoadGamePad();
    const int pads[][2] = { { 6, 15 }, { 6, 21 }, { 4, 12 }, { 8, 30 }, { 0, 3 } };
    {
        Recording out("gamepad");
        for (auto [width, height] : SIZES)
            for (int pad = 0; pad < 5; pad++)
                for (int variant = 0; variant < 5; variant++)
                {
                    connect(pads[pad][0], pads[pad][1]);
                    if (variant == 1) press(1);
                    if (variant == 2 && gamepad_axes > 4)
                    {
                        gamepad_mapping[0] = gamepad_mapping[1] = 0xFE;
                        gamepad_mapping[2] = gamepad_mapping[3] = 0xFC;
                        gamepad_mapping[4] = gamepad_mapping[5] = 4;
                        gamepad_mapping[6] = 0xFF;
                        gamepad_keyb_focus = 3;
                        InvertMap(2 * gamepad_axes + gamepad_buttons);
                    }
                    if (variant == 3) press(5);
                    if (gamepad_assembly != (variant == 3)) Swap(0);
                    gamepad_swap_stamp = 0;
                    Grid grid(width, height);
                    if (variant == 4)
                    {
                        // Something is dragged; it needs the layout of a frame before.
                        Grid before(width, height);
                        PaintGamePad(before.cells.data(), width, height, 1);
                        GamePadContact(0, 0, gamepad_layout_x + 37, gamepad_layout_y - 17, 1);
                        GamePadContact(0, 1, width / 2, height / 2, 1);
                    }
                    PaintGamePad(grid.cells.data(), width, height, 1);
                    out.add(std::to_string(pads[pad][0]) + "_" + std::to_string(pads[pad][1]) + "_" + std::to_string(variant), grid);
                }
        // Changing to the other pad takes 16 steps of 16384 us.
        connect(6, 15);
        press(3);
        if (gamepad_assembly) Swap(0);
        Swap(1000000);
        for (int time = 0; time < 17; time += 4)
        {
            Grid grid(106, 76);
            PaintGamePad(grid.cells.data(), 106, 76, 1000000 + time * 16384 + 100);
            out.add("swap_" + std::to_string(time), grid);
        }
    }

    Steps out("gamepad");
    for (int pad = 0; pad < 4; pad++)
    {
        const int width = 106, height = 90;
        connect(pads[pad][0], pads[pad][1]);
        if (gamepad_assembly) Swap(0);
        gamepad_swap_stamp = 0;
        Grid grid(width, height);
        PaintGamePad(grid.cells.data(), width, height, 1);
        out.file << "connect " << pads[pad][0] << ' ' << pads[pad][1] << " = " << pad_state() << '\n';
        for (int step = 0; step < 2500; step++)
        {
            static const char keys[] = "abxyefgrlsduozcqi  \n\n\n";
            int kind = pick(10);
            if (kind < 5)
            {
                int key = pick(2) ? 3 + pick(4) : keys[pick(sizeof keys - 1)];
                if ((key == 'c' || key == 'z' || key == 'q') && pick(4)) key = 'r';
                if (key == ' ') key = 0;
                if (key == '\n') key = 1;
                GamePadKeyb(key, 1);
                out.file << "key " << key;
            }
            else if (kind < 9)
            {
                // A contact goes from an output, a slot or a button to a slot or anywhere.
                int event = gamepad_contact < 0 ? 0 : 1 + pick(3);
                if (event == 1 && pick(4) == 0) event = 3;
                int inputs = 2 * gamepad_axes + gamepad_buttons;
                int slot = pick(inputs);
                int x = gamepad_input_xy[2 * slot] + pick(3), y = gamepad_input_xy[2 * slot + 1] + pick(3);
                if (gamepad_keyb_focus < inputs && pick(3) == 0)
                {
                    x = gamepad_input_xy[2 * gamepad_keyb_focus] + 1;
                    y = gamepad_input_xy[2 * gamepad_keyb_focus + 1] + 1;
                }
                int target = pick(8);
                if (event != 2 && target < 2)
                {
                    x = gamepad_layout_x + gamepad_button_xy[2 * (slot % 15)] + pick(3) - 1;
                    y = gamepad_layout_y - gamepad_button_xy[2 * (slot % 15) + 1];
                }
                if (event != 2 && target == 2)
                {
                    x = gamepad_layout_x + gamepad_half_axis_xy[2 * (slot % 12)];
                    y = gamepad_layout_y - gamepad_half_axis_xy[2 * (slot % 12) + 1] + pick(3) - 1;
                }
                if (target == 3)
                {
                    int ui = pick(3);
                    x = gamepad_layout_x + ui_proto[ui].src_x + pick(8);
                    y = gamepad_layout_y - ui_proto[ui].src_y - pick(4);
                }
                if (target == 4)
                {
                    x = gamepad_layout_x + gamepad_swap_xy[0];
                    y = gamepad_layout_y - gamepad_swap_xy[1];
                }
                if (event == 2 && pick(3) == 0)
                {
                    x = gamepad_contact_from[0];
                    y = gamepad_contact_from[1];
                }
                GamePadContact(0, event, x, y, 1);
                out.file << "contact " << event << ' ' << x << ' ' << y;
            }
            else
            {
                int input = pick(gamepad_axes + gamepad_buttons), value = pick(3) * 32767;
                uint32_t outputs[4];
                if (input < gamepad_axes)
                {
                    value -= 32767;
                    UpdateGamePadAxis(input, value, outputs);
                }
                else UpdateGamePadButton(input - gamepad_axes, value / 2, outputs);
                out.file << "input " << input << ' ' << (input < gamepad_axes ? value : value / 2);
            }
            gamepad_swap_stamp = 0;
            out.file << " = " << pad_state() << '\n';
        }
    }
}

int main(int argc, char** argv)
{
    if (argc != 3) fail("usage: record_menu ASSETS_DIR OUTPUT_DIR");
    output = argv[2];
    snprintf(base_path, sizeof base_path, "%s/../", argv[1]);
    // The menu reports everything it does.
    freopen("/dev/null", "w", stdout) || freopen("NUL", "w", stdout);
    LoadFont1();
    if (!LoadMainMenuSprites(base_path) && !menu_bk_img) fail("cannot load the menu");
    game = (Game*)calloc(1, sizeof(Game));
    record_talk_box();
    record_talk_steps();
    record_keyboard();
    record_main_menu();
    record_main_menu_steps();
    record_game_menu();
    record_gamepad();
}
