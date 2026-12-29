# The game in a browser

`scripts/build-web.sh` writes everything into `engine-port/.web`: the page, the game compiled to
WebAssembly, `game.pack` with the files that every game needs, and one pack for each map. The
packs are only downloaded when they are needed. Browsers need WebGL 2.

`notices.txt` names what has terms of its own: `assets/NOTICES.txt`, and for each map in the packs
the files of `NAME.licenses`, or `NOTICE.txt` and `ATTRIBUTION.md`, beside the map. The page links it
in *Controls*. Keep it, `asciicker-license.txt` and `libraries.txt`, the licenses
of the Rust libraries (`web/libraries.mjs`, needs node), with the page.

## Try it

    cargo run --release -- server --bind 127.0.0.1 --port 8765 --web .web

and open <http://127.0.0.1:8765/>. The server hands out the page and the game connects to it.

The page begins with the maps. Nothing is chosen, and no map is downloaded before somebody has
chosen one and pressed *PLAY*. The maps of the list are played alone, in the page. A server decides
about its map (`server --map FILE`), so the page shows servers apart from them and says which map is
played there. If that has changed when somebody wants to join, it says so and waits for *PLAY* again.
Only servers in C++ do not tell their map. In the game, *CHANGE MAP* in the menu leads back to the
maps, and *Back to the game* from there.

The address of the page can choose: `?player=NAME&server=HOST:PORT&map=NAME.a3d&skin=witch`. `map` is
for playing alone, or for a server that does not tell its map; `numabe/NAME.a3d` tells maps of the
same name apart. Such an address still waits for *PLAY*.

The featured maps use the same A3D files as the CP437 runtime. Moon is its
existing Y8 demo. The separate original and local Y8 maps remain available
when installed. The source SHA-256 values are:

| Map | A3D SHA-256 |
| --- | --- |
| Moon (Y8 demo) | `1e17af62b0bbf459a731834f9d363ace3e8309c62539adb7cd2295576a1c5125` |
| SBU campus | `d5c31b3472175a2669e0d918ea50ba56526c048ccc4efd0c4a2616e4cdc1b84c` |
| Numabe | `9779fbc2063f793f5547331ff2276f9116b923d879b8eb34e49082e8ff6eeab8` |
| Sculpture Garden | `fb6cc41d597caeff6ceb39dd98ae2d515a5b70a71796a5415675ac2806e80bb3` |

From `engine-port`, run `bash scripts/fetch_assets.sh`,
`bash scripts/fetch_numabe.sh`, `python3 scripts/fetch_shared_maps.py --featured`,
and `python3 scripts/fetch_shared_maps.py` to install them. The last two
commands verify the downloaded files against their source manifests. Garden
includes non-commercially licensed source material. Its attribution and license
records travel with the map in `notices.txt`.

Browser extensions that use single keys, such as Vimium, leave these to the game, because its canvas
counts as something to write in. Vimium keeps `Esc` for itself; `\` closes the menu as well.

## On GitHub Pages

<https://rikiworld.com/asciicker-rust-port/> is this page without a server, for playing alone.
`.github/workflows/pages.yml` builds and publishes it when it is started by hand. It names the maps
that are published, always together with the original one: a name such as `big_map.a3d` means the
maps with this file name in `assets/a3d` and in its folders, and no others. The maps of Y92 that
`import_y92_maps.py` fetches are not among them; some have statues that are not free for every use.

A page that was opened before a new version cannot load further maps if the format of the packs has
changed, and asks to refresh it.

## Host it

The server of the game can do it alone (`--web`), but only without encryption. For `https` put it
behind a web server, which can also hand out the files itself. A page from `https` can only use
servers with encryption (`wss`), and expects them on port 443 unless the address names another.
For nginx:

    server {
        listen 443 ssl;
        server_name game.example.org;
        # ssl_certificate ...

        root /opt/asciicker/web;           # content of .web
        types {
            text/html html;  text/css css;  text/javascript js;  application/json json;
            application/wasm wasm;  image/png png;  text/plain txt;
            application/octet-stream pack;
        }
        gzip_static on;                    # the .gz files beside the large ones

        location = / {
            try_files /index.html =404;
            add_header Cache-Control "no-cache";
        }
        location = /index.html {
            add_header Cache-Control "no-cache";
        }
        location / {
            # The page asks for its files with ?v=VERSION.
            add_header Cache-Control "public, max-age=31536000, immutable";
        }

        location /ws/ {
            proxy_pass http://127.0.0.1:8080;
            proxy_http_version 1.1;
            proxy_set_header Upgrade $http_upgrade;
            proxy_set_header Connection "upgrade";
            proxy_set_header Host $host;
            proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
            proxy_read_timeout 3600s;
            proxy_send_timeout 3600s;
            proxy_buffering off;
        }
        location = /health {
            proxy_pass http://127.0.0.1:8080;
            add_header Cache-Control "no-store";
        }
    }

The page asks `/health` to learn whether there is a server at its own address, and any server for
its map. Start that one with
`--bind 127.0.0.1`, so that nobody goes around nginx. The headers `Cross-Origin-Opener-Policy`
and `Cross-Origin-Embedder-Policy`, which the C++ page needs for its sound, are not needed: the
game uses neither threads nor shared memory.

The game reserves 140 MB of memory when it starts (`MEMORY` in `page.js`), which is enough for
all maps of the menu but NUMABE TOWN. That one needs 266 MB; whether a phone allows that has not
been tried.

A pack is only for the game that was built with it: copy the packs and the game together.

JavaScript that a player types into the talk box (`\` at its start) runs in the page, as in C++:
only what the player enters, never what others say. It is not a sandbox, so give the game a host
name without sign-ins of anything else.

## The map editor of Numabe

`scripts/build-web-classic.sh` builds only the renderer, as `index.js`, `index.wasm` and
`index.data` in `engine-port/.web-classic`. They have the functions of the C++ files of these
names (`ClassicLoadMap`, `ClassicRender` and so on), so the folder can take the place of
`numabe/.web-classic`, with `notices.txt`, `libraries.txt` and the license of the sprites. `web/classic/compare.mjs` compares the pictures of both.
