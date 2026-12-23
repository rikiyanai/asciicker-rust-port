// The scenes of record_server.cpp.

static void play_scenes()
{
    Scene s("walk");
    s.start(10, 20, 1);
    s.join(0, "one", "");
    s.tick(5);
}
