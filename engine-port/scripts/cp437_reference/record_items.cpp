// Records the inventory panel, the strip with the items within reach and the line about
// the items. The *.inc files are cut out of the runtime by record_ui.sh.

#include "render.h"
#include "game.h"
#include "actor_visual_profile_runtime.h"
#include "authoritative_item_query_surface.h"
#include "authoritative_world_item_appearance.h"
#include "authoritative_world_item_pickup_strip.h"
#include "minimap_renderer.h"
#include "sprite_registry.h"

#include "record_ui.h"

Server* volatile server = nullptr;

bool RequestPickupAuthoritativeWorldItemByListIndex(Game*, int) { return false; }

static Sprite* picture(uint16_t definition)
{
    static Sprite* const sword = load_sprite("grid-small-sword.xp");
    static Sprite* const axe = load_sprite("grid-big-axe.xp");
    return definition == 409 ? sword : definition == 412 ? axe : nullptr;
}

Sprite* ResolveAuthoritativeItemSprite2D(const AuthoritativeItemState* item, uint8_t* reason)
{
    *reason = 0;
    return item ? picture(item->item_definition_id) : nullptr;
}

#include "layout.inc"
}

static Game* game(int scene_shift, int bars_pos)
{
    Game* g = (Game*)calloc(1, sizeof(Game));
    g->ui.bars_pos = bars_pos;
    g->camera.scene_shift = scene_shift;
    return g;
}

// Item i has the number 100 * i + 7. Every third one is used. After a sword and a wolf
// come one that the catalog lacks and one that the server does not describe.
static void own_items(int count)
{
    static const uint16_t definitions[] = { 409, 412, 999, 0 };
    AuthoritativeItemServerState& state = server->authority.auth_item;
    state = AuthoritativeItemServerState();
    state.item_local_owned_count = count;
    for (int i = 0; i < count; i++)
    {
        state.item_local_ids[i] = 100 * i + 7;
        AuthoritativeItemState& item = state.items[i];
        item.item_id = 100 * i + 7;
        item.item_definition_id = definitions[i % 4];
        item.v2_state_flags = i % 3 == 1 ? APPEARANCE_ITEM_STATE_EQUIPPED : 0;
        item.valid = i % 4 != 3;
    }
}

static std::string join(std::initializer_list<int> values)
{
    std::string name;
    for (int value : values) name += (name.empty() ? "" : "_") + std::to_string(value);
    return name;
}

static void record_panel()
{
    Recording frames("inventory_frame"), lists("inventory_list"), hints("item_hint");
    SpriteRegistry::inventory_sprite = load_sprite("inventory.xp");
    for (auto [width, height] : SIZES)
    {
        for (int shift : { 1, 20, 39 })
            for (int bars_pos : { 7, 6, 0 })
            {
                Grid grid(width, height);
                AnsiCell* ptr = grid.cells.data();
                Game* g = game(shift, bars_pos);
                InventoryViewState& inventory_view = g->inventory_view;
                inventory_view.UpdateLayout(width, height, shift, bars_pos);
                {
#include "frame.inc"
                }
                frames.add(join({ shift, bars_pos }), grid);
                free(g);
            }
        const int cases[][3] = { { 39, 0, 0 }, { 39, 1, 0 }, { 39, 2, 1 }, { 39, 4, 2 }, { 39, 4, 3 },
            { 39, 12, 0 }, { 39, 12, 5 }, { 39, 12, 11 }, { 37, 12, 1 }, { 11, 12, 4 }, { 11, 0, 0 } };
        for (const auto [shift, count, focus] : cases)
        {
            Grid grid(width, height);
            AnsiCell* ptr = grid.cells.data();
            Game* g = game(shift, 7);
            InventoryViewState& inventory_view = g->inventory_view;
            AuthoritativeClientState& authoritative = g->authoritative;
            g->ui.show_inventory = true;
            own_items(count);
            inventory_view.UpdateLayout(width, height, shift, 7);
            inventory_view.authoritative_inventory_focus = focus;
            {
#define this g
#include "list.inc"
#undef this
            }
            lists.add(join({ shift, count, focus }), grid);

            if (count)
            {
                Grid grid(width, height);
                AnsiCell* ptr = grid.cells.data();
                {
#include "hint.inc"
                }
                hints.add(join({ count, focus }), grid);
            }
            free(g);
        }
    }
}

static void record_strip()
{
    Recording out("pickup_strip");
    Sprite* const pictures[] = { load_sprite("grid-apple.xp"), load_sprite("grid-small-sword.xp"),
        load_sprite("item-shield.xp"), load_sprite("grid-big-axe.xp"), load_sprite("item-wine.xp") };
    for (auto [width, height] : SIZES)
        for (int shift : { 0, 21, 39 })
            for (int count : { 0, 1, 2, 5, 12 })
                // The highlight of pictures with an even width loses their number in C++.
                for (int focus : { 0, 1, 2 })
                {
                    Grid grid(width, height);
                    AnsiCell* ptr = grid.cells.data();
                    Game* g = game(shift, 7);
                    InputState& input = g->input;
                    InventoryViewState& inventory_view = g->inventory_view;
                    input.pad_item = focus;
                    auto* appearance = (AuthoritativeWorldItemAppearanceFrame*)
                        calloc(1, sizeof(AuthoritativeWorldItemAppearanceFrame));
                    appearance->pickup_row_count = count;
                    for (int i = 0; i < count; i++)
                        appearance->pickup_rows[i].pickup_sprite_2d = pictures[i % 5];
                    RenderAuthoritativeWorldItemPickupStrip(g, ptr, width, height, shift, nullptr, appearance);
#include "focus.inc"
                            }
                        }
                    out.add(join({ shift, count, focus }), grid);
                    free(appearance);
                    free(g);
                }
}

void record_items()
{
    server = new Server();
    record_panel();
    record_strip();
}
