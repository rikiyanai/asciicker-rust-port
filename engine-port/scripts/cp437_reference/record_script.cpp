// Asks C++ `akAPI_Call` for every value that scripts can query and prints the start of the
// buffer it fills, one line for each function: its number and 16 bytes in hex.
#include <stdio.h>
#include <string.h>

#include "game.h"
#include "game_api.h"

Game* game = nullptr;
Server* volatile server = nullptr;
void akAPI_Exec(const char*, int, bool) {}
void akAPI_CB(int) {}

int main()
{
    game = (Game*)calloc(1, sizeof(Game));
    akAPI_Buff = calloc(1, AKAPI_BUF_SIZE);

    // The same values are in crates/script/tests/runtime.rs.
    LocalPlayerState& player = game->player;
    const float pos[3] = { 12.34f, -5.6f, 1234.5f };
    player.mp_move.has_authoritative_snapshot = true;
    memcpy(player.mp_move.auth_state.pos, pos, sizeof(pos));
    player.mp_move.auth_state.player_dir = 123.4f;
    player.prev_yaw = -45.25f;
    strcpy(player.name, "Ann");
    player.mount_state = 2;
    player.combat_state = 1;
    player.prev_grounded = true;
    game->session.water = 55;
    const float light[4] = { 1, 0, 1, .5f };
    memcpy(game->session.light, light, sizeof(light));

    for (int id : { 0, 2, 4, 6, 8, 10, 14, 16, 200 })
    {
        memset(akAPI_Buff, 0, 16);
        akAPI_Call(id);
        printf("%d ", id);
        for (int i = 0; i < 16; i++)
            printf("%02x", ((unsigned char*)akAPI_Buff)[i]);
        printf("\n");
    }
}
