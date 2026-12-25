// The scenes of record_server.cpp.

enum { PICKUP = 1, DROP, USE, PLACE };
enum { SHIELD = 402, SWORD = 409, HELMET, ARMOUR, WOLF, BEE, CROSSBOW = 417, BLOCK = 420, TALL_BLOCK };
enum { JUMP = 1, FLY = 2 };
const int FIRST_NPC = SVR_MAX_CLIENTS;

// Coming and going, walking, talking, skins.
static void session()
{
    Scene s("session");
    s.item(SWORD, 14, 20);
    s.item(BLOCK, 18, 24, 77);
    s.item(SHIELD, 40, 24, 77);
    s.item(999, 1, 1);
    s.start(10, 20, 1);
    s.join(0, "one", "wallace");
    s.tick(4);
    s.join(1, "two", "Grandma");
    s.join(2, "one", "witch"); // refused, the name is taken
    s.tick(3);
    for (int i = 0; i < 90; i++)
    {
        s.move(0, 0, 1, i * 7.0f - 300, i % 25 == 3 ? JUMP : 0);
        if (i < 60) s.move(1, 0.5f, -0.7f, 30);
        if (i == 10) s.talk(0, "hello there");
        if (i == 11) s.talk(1, "");
        if (i == 20 || i == 23 || i == 40) s.next_skin(1);
        if (i == 30) s.join(2, "three", "dracula", false);
        if (i == 50) s.leave(1);
        if (i == 60) s.join(1, "two", "witch");
        s.tick();
    }
    s.leave(0);
    s.tick(2);
    s.leave(1);
    s.leave(2);
    s.tick(3);
    s.join(0, "one", "grandma"); // the world has started anew
    s.tick(5);
}

// Walks up to the nearest living enemy and hits it.
static void attack(Scene& s, int player, int i, float reach)
{
    const SvrPlayerState& p = s.player(player);
    int best = -1;
    float best_d = 1e9f;
    for (int n = 0; n < s.state->npc_count; n++)
    {
        const SvrNpcState& npc = s.npc(n);
        const float dx = npc.pos[0] - p.pos[0], dy = npc.pos[1] - p.pos[1];
        const float d = sqrtf(dx * dx + dy * dy);
        if (npc.active && !npc.death_tick && npc.disposition == SVR_NPC_HOSTILE && d < best_d)
            best = n, best_d = d;
    }
    if (best < 0) return;
    s.move(player, 0, best_d > reach ? 1.0f : 0.0f, s.yaw_to(player, s.npc(best).pos[0], s.npc(best).pos[1]));
    if (i % 13 == 0) s.swing(player);
}

// Swords, enemies of all kinds, death, the beam and the return.
static void fight()
{
    Scene s("fight");
    s.item(SWORD, 12, 20, 1);
    s.item(ARMOUR, 9, 22, 2);
    s.item(HELMET, 10, 18, 3);
    s.enemies(35, 30, 3, 1, 3, 11, 5, 1, 0);
    s.enemies(-20, 35, 2, 2, 2, 0, 11, 1, 2);
    s.enemies(60, -30, 1, 3, 2, 3, 3, 0, 0);
    s.start(10, 20, 5);
    s.join(0, "one", "wallace");
    s.join(1, "two", "dracula");
    s.tick(2);
    s.arm(0);
    s.act(0, PICKUP, 1);
    s.act(0, PICKUP, 2);
    s.act(0, PICKUP, 3);
    s.act(1, PICKUP, 3); // skins without gear
    for (int i = 0; i < 900; i++)
    {
        attack(s, 0, i, 2);
        if (i % 40 < 20) s.move(1, 0.3f, 1, i * 0.5f);
        else s.move(1, 0, 0, 0);
        s.act(0, PICKUP, 1);
        s.tick();
    }
}

// Bolts between players and at enemies, aimed and not, and swings that come too early.
static void crossbow()
{
    Scene s("crossbow");
    s.item(CROSSBOW, 12, 20, 1);
    s.item(CROSSBOW, 8, 20, 2);
    s.item(SWORD, 8, 19, 3);
    s.enemies(16, 34, 2, 4, 6, 0, 0, 0, 1);
    s.start(10, 20, 9);
    s.join(0, "one", "wallace");
    s.join(1, "two", "wallace");
    s.tick(2);
    s.arm(0);
    s.arm(1);
    s.act(0, PICKUP, 1);
    s.act(1, PICKUP, 2);
    s.act(1, PICKUP, 3);
    s.tick();
    for (int i = 0; i < 500; i++)
    {
        s.move(0, i % 60 < 30 ? 1.0f : -1.0f, 0, 0);
        s.move(1, 0, i % 50 < 25 ? 1.0f : -1.0f, 45);
        if (i % 13 == 0) s.swing(0, i % 39 == 0 ? 1 : i % 39 == 13 ? FIRST_NPC : -1);
        if (i % 17 == 0) s.swing(1);
        if (i == 100 || i == 104) s.swing(1);
        if (i % 90 == 20) s.act(1, USE, 3);
        if (i % 90 == 21) s.act(1, USE, 2);
        s.act(1, PICKUP, 2);
        s.tick();
    }
}

// Riding, changing mounts and falling off.
static void mounts()
{
    Scene s("mounts");
    s.item(WOLF, 12, 20, 1);
    s.item(BEE, 10, 23, 2, 501);
    s.item(SWORD, 8, 18, 3);
    s.enemies(20, 60, 2, 1, 1, 0, 0, 1, 0);
    s.start(10, 20, 3);
    s.join(0, "one", "wallace");
    s.tick(2);
    s.act(0, PICKUP, 1);
    s.tick();
    s.arm(0);
    s.act(0, PICKUP, 1);
    s.act(0, PICKUP, 3);
    s.tick(20);
    s.join(1, "two", "witch");
    s.tick();
    s.act(0, PICKUP, 2);
    s.tick(5);
    s.next_skin(0);
    s.act(0, USE, 1);
    for (int i = 0; i < 40; i++)
    {
        s.move(0, 0, 1, 90, i % 10 == 0 ? JUMP : 0);
        s.tick();
    }
    s.act(0, USE, 2);
    for (int i = 0; i < 60; i++)
    {
        s.move(0, 0.4f, 1, 200, i % 20 < 8 ? JUMP : 0);
        if (i % 14 == 0) s.swing(0);
        s.tick();
    }
    s.act(0, USE, 2); // gets off and drops it
    s.act(0, PICKUP, 2);
    s.tick(30);
    s.act(0, PICKUP, 2);
    s.tick(31);
    s.act(0, PICKUP, 2);
    s.tick();
    s.act(0, USE, 0xFFFF);
    s.tick();
    s.act(0, DROP, 1);
    s.tick();
    s.act(0, USE, 2);
    for (int i = 0; i < 300; i++)
    {
        attack(s, 0, i, 1);
        s.tick();
    }
}

// Holding, placing, stacking and refusing blocks, and walking against them.
static void blocks()
{
    Scene s("blocks");
    for (int i = 0; i < 7; i++) s.item(i % 3 == 2 ? TALL_BLOCK : BLOCK, 8 + i, 21, 10 + i);
    s.start(10, 20, 4);
    s.join(0, "one", "wallace");
    s.join(1, "two", "grandma");
    s.tick(3);
    for (int i = 0; i < 7; i++) s.act(0, PICKUP, 10 + i);
    s.act(0, PLACE, 10); // not in the hands
    s.tick(2);
    for (int round = 0; round < 28; round++)
    {
        const int id = 10 + round % 7;
        s.act(0, USE, id);
        s.tick();
        for (int i = 0; i < 6 + round % 5; i++)
        {
            s.move(0, 0, round % 4 == 3 ? 0.0f : 1.0f, round * 47.0f - 180, round % 6 == 5 ? JUMP : 0);
            s.move(1, 0, 1, s.yaw_to(1, s.player(0).pos[0], s.player(0).pos[1]));
            s.tick();
        }
        s.act(0, PLACE, id);
        if (round % 5 == 4) s.act(0, PLACE, id);
        s.tick();
        if (round == 9) s.join(2, "three", "witch");
        if (round % 3 == 2)
            for (int i = 0; i < 7; i++) s.act(round % 2, PICKUP, 10 + i);
        if (round == 20) s.act(1, DROP, 0xFFFF);
    }
    s.leave(1);
    s.tick(5);
}

// A sword against blocks from many distances, and a weapon that breaks none.
static void breaking()
{
    Scene s("breaking");
    s.item(SWORD, 11, 20, 1);
    s.item(CROSSBOW, 9, 20, 2);
    for (int i = 0; i < 6; i++) s.item(i % 3 == 2 ? TALL_BLOCK : BLOCK, 24 + i, 21, 10 + i);
    s.start(10, 20, 6);
    s.join(0, "one", "wallace");
    s.join(1, "two", "grandma");
    s.tick(2);
    s.arm(0);
    s.act(0, PICKUP, 1);
    s.act(0, PICKUP, 2);
    s.act(0, USE, 1);
    for (int i = 0; i < 40; i++)
    {
        s.move(1, 0, 1, s.yaw_to(1, 30, 21));
        s.tick();
    }
    for (int i = 0; i < 6; i++) s.act(1, PICKUP, 10 + i);
    s.move(1, 0, 0, 0);
    s.tick(20);
    const auto standing = [&]() -> const SvrItemState*
    {
        for (const SvrItemState& it : s.state->items)
            if (it.active && it.owner_id == 0xFFFF && (it.placed_flags & SVR_PLACED_ITEM_COLLIDABLE)) return &it;
        return 0;
    };
    int next = 10;
    for (int round = 0; round < 14; round++)
    {
        if (!standing() && next < 16)
        {
            s.act(1, USE, next);
            s.tick(2);
            s.act(1, PLACE, next++);
            s.tick(2);
        }
        if (round == 1) s.break_blocks();
        const SvrItemState* block = standing();
        const float x = block ? block->pos[0] : 30, y = block ? block->pos[1] : 21;
        if (round == 5) s.act(0, USE, 2);
        if (round == 6) s.act(0, USE, 1);
        for (int i = 0; i < 150; i++)
        {
            const SvrPlayerState& p = s.player(0);
            const float dx = x - p.pos[0], dy = y - p.pos[1], d = sqrtf(dx * dx + dy * dy);
            // First away, then nearer in small steps.
            const float goal = i < 30 ? 14 : 8.8f - (i - 30) / 13 * 0.25f - round * 0.02f;
            const bool is_away = i < 30 && d < goal;
            s.move(0, 0, is_away || d > goal ? 0.6f : 0, s.yaw_to(0, x, y) + (is_away ? 180.0f : 0));
            if (i % 13 == 12) s.swing(0);
            s.tick();
        }
    }
}

// Lost, repeated and too many messages.
static void limits()
{
    Scene s("limits");
    s.item(SWORD, 12, 20, 1);
    s.start(10, 20, 4);
    s.join(0, "one", "wallace");
    s.join(1, "two", "grandma", false);
    s.join(2, "three", "witch");
    s.tick(3);
    s.arm(0);
    s.act(0, PICKUP, 1);
    s.move(1, 1, 0, 10);
    s.tick(12); // stops after a while
    s.seq[1] -= 1;
    s.move(1, 1, 0, 10); // the number was used before
    s.tick();
    s.seq[1] = 0x7FF0;
    s.move(1, 0, 1, 10);
    s.tick(2);
    s.seq[1] = 0xFFF8;
    s.move(1, 0, 1, 10); // counts as old
    s.tick();
    s.seq[1] = 0x7FFF;
    for (int i = 0; i < 11; i++)
    {
        for (int k = 0; k < 13; k++) s.move(1, 0, 1, 10);
        s.swing(0);
        s.tick();
    }
    for (int i = 0; i < 70; i++) s.move(2, 0, 1, 10);
    s.tick(4);
    s.acks[2] = false;
    s.tick(40);
    s.acks[2] = true;
    s.tick(5);
    s.join(1, "two", "dracula");
    s.tick(5);
}

// Three players who do anything at any time around a place.
static void anything(const char* name, uint32_t seed, int ticks, float x = 10, float y = 20)
{
    Scene s(name);
    s.script_random = seed;
    const uint16_t kinds[] = { SWORD, CROSSBOW, WOLF, BEE, BLOCK, TALL_BLOCK, SHIELD, HELMET, ARMOUR, BLOCK };
    const int item_count = 24;
    for (int i = 0; i < item_count; i++)
        s.item(kinds[i % 10], x + s.random(50) - 25, y + s.random(50) - 25, i + 1);
    s.enemies(x + 35, y + 10, 3, 2, 4, 5, 5, 2, 1);
    s.enemies(x - 40, y - 10, 3, 1, 3, 2, 8, 1, 2);
    s.start(x, y, seed);
    const char* names[] = { "ann", "bob", "cat" };
    bool present[3] = {};
    float yaw[3] = {};
    int heading[3][2] = {};
    int swung[3] = {};
    for (int t = 0; t < ticks; t++)
    {
        for (int i = 0; i < 3; i++)
        {
            if (!present[i])
            {
                if (s.random(20) == 0)
                {
                    s.join(i, names[i], "wallace", s.random(4) != 0);
                    present[i] = true;
                    s.tick();
                    if (s.random(4) != 0) s.arm(i);
                }
                continue;
            }
            if (s.random(600) == 0) { s.leave(i); present[i] = false; continue; }
            if (s.random(15) == 0)
            {
                yaw[i] = s.random(360) - 180;
                heading[i][0] = s.random(3) - 1;
                heading[i][1] = s.random(4) ? 1 : s.random(3) - 1;
            }
            if (s.random(8)) s.move(i, heading[i][0], heading[i][1], yaw[i], s.random(12) ? 0 : JUMP);
            if (s.random(3) == 0) s.act(i, PICKUP, 1 + s.random(item_count));
            if (s.random(25) == 0) s.act(i, USE, s.random(5) ? 1 + s.random(item_count) : 0xFFFF);
            if (s.random(8) == 0) s.act(i, PLACE, 1 + s.random(item_count));
            if (s.random(90) == 0) s.act(i, DROP, 0xFFFF);
            if (t - swung[i] > 12 && s.random(4) == 0) { s.swing(i, s.random(3) ? -1 : s.random(60)); swung[i] = t; }
        }
        s.tick();
    }
}

// Two players cross the port's map: on foot, on a wolf and on a bee, over hills and roofs and into the water.
static void journey(const char* name, uint32_t seed, float x, float y)
{
    Scene s(name);
    s.script_random = seed;
    s.item(WOLF, x + 1, y, 1);
    s.item(BEE, x, y + 1, 2);
    s.start(x, y, seed);
    s.join(0, "one", "wallace");
    s.join(1, "two", "grandma");
    s.tick(2);
    float yaw[2] = {};
    for (int t = 0; t < 3000; t++)
    {
        if (t == 1000) s.act(0, PICKUP, 1), s.act(1, PICKUP, 2);
        if (t == 1010) s.act(0, USE, 1), s.act(1, USE, 2);
        for (int i = 0; i < 2; i++)
        {
            // Mostly straight on, so that they get far; home again for the mounts.
            if (s.random(60) == 0) yaw[i] = s.random(360) - 180;
            if (t > 700 && t < 1000) yaw[i] = s.yaw_to(i, x, y);
            s.move(i, s.random(3) - 1, 1, yaw[i], s.random(40) ? 0 : JUMP);
        }
        s.tick();
    }
}

// How a player with a sword fights an enemy that has only its fists.
enum Tactics
{
    AUTOMATIC, // run at it with the automatic attack, which swings every half second
    CONTACT,   // stand and swing whenever it is within reach
    RECIPE,    // of the watchdog of the runtime: walk up, stop, wait 300 ms, seven times Enter for 120 ms
               // with 700 ms between them; again if both are still alive
    RECIPE_AUTOMATIC, // the same while the automatic attack is on, which the runtime cannot turn off
};
static const char* const TACTICS[] = { "automatic", "contact", "recipe", "recipe_automatic" };

// The enemy waits in one of eight directions, 0 is east, 2 is north.
static void duel(Tactics tactics, int direction, uint32_t seed)
{
    const std::string name = std::string("duel_") + TACTICS[tactics] + "_" + std::to_string(direction) + "_" +
        std::to_string(seed);
    Scene s(name.c_str());
    s.item(SWORD, 10, 20, 1);
    s.enemies(10 + 40 * (float)cos(direction * M_PI / 4), 20 + 40 * (float)sin(direction * M_PI / 4), 1, 20, 20, 0, 0, 0, 0);
    s.start(10, 20, seed);
    s.join(0, "one", "wallace");
    s.tick(2);
    s.arm(0);
    s.act(0, PICKUP, 1);
    s.tick();
    if (s.state->items[0].owner_id != 0 || !s.state->items[0].equip_slot_kind_id) fail("the player has no sword");
    int last_swing = -15, stopped = -1, hits[2] = {}, hp[2] = { s.player(0).hp, s.npc(0).hp }, near_ticks = 0;
    const int first_tick = s.state->tick;
    for (int i = 0; i < 1800 && !s.player(0).death_tick && !s.npc(0).death_tick; i++)
    {
        const float x = s.npc(0).pos[0], y = s.npc(0).pos[1];
        const float distance = hypotf(x - s.player(0).pos[0], y - s.player(0).pos[1]);
        bool walks = tactics == AUTOMATIC && distance >= 3, swings = tactics != RECIPE;
        if (tactics == CONTACT)
            swings = distance < 3.4f;
        if (tactics == RECIPE || tactics == RECIPE_AUTOMATIC)
        {
            const int waited = i - stopped;
            if (stopped >= 0 && waited > 9 + 7 * 25)
                stopped = -1;
            else if (stopped < 0 && distance < 3)
                stopped = i;
            walks = stopped < 0;
            swings |= stopped >= 0 && waited >= 9 && (waited - 9) % 25 == 0;
        }
        s.move(0, 0, walks, s.yaw_to(0, x, y));
        if (swings && i - last_swing >= 15)
        {
            s.swing(0);
            last_swing = i;
        }
        s.tick();
        near_ticks += distance < 3.5f;
        const int now[2] = { s.player(0).hp, s.npc(0).hp };
        for (int k = 0; k < 2; k++)
            if (now[k] < hp[k]) hits[k]++, hp[k] = now[k];
    }
    printf("%s: %s, taken %d hits %d damage, given %d hits %d damage, %d ticks within reach of ", name.c_str(),
        s.npc(0).death_tick ? "won" : s.player(0).death_tick ? "lost" : "open",
        hits[0], 100 - hp[0], hits[1], 50 - hp[1], near_ticks);
}

static void play_scenes()
{
    session();
    fight();
    crossbow();
    mounts();
    blocks();
    breaking();
    limits();
    anything("anything_1", 11, 1500);
    anything("anything_2", 12, 1500);
    anything("map_anything", 13, 1500, 0, 0);
    journey("map_journey_1", 14, 0, 0);
    journey("map_journey_2", 15, 100, 60);
    for (int tactics = AUTOMATIC; tactics <= RECIPE_AUTOMATIC; tactics++)
        for (int direction = 0; direction < 8; direction += 3)
            duel((Tactics)tactics, direction, direction + 1);
}
