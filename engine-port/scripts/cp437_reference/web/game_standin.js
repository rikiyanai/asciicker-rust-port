// Stands in for the compiled game (index.js, index.wasm) in web/game_web.html of the C++ runtime,
// which the public repository does not contain. All of the page itself stays as it is: how it joins,
// takes messages, notices the end of a connection and connects again. This only says that the game
// is ready after the first whole snapshot, and accepts snapshots as the game does.
'use strict';
var FS = { mkdir() {}, mount() {}, syncfs(_, done) { setTimeout(done, 0, null); } };
var IDBFS = {};
var standin = { joins: [], packets: {}, isReady: 0 };
(function () {
  const OUT = 1024, CELLS = 4096;
  const memory = new ArrayBuffer(16 << 20);
  Module.HEAP8 = new Int8Array(memory);
  Module.HEAPU8 = new Uint8Array(memory);
  // As `Contract::numabe` in crates/sim/src/protocol/contract.rs and numabe/config of the runtime.
  const contract = {
    appearance_contract_version: 4,
    bundle_hash: '10ad00f7eb1efe9d75870b18e5ca5913d3f4062f6cae9e672cd3ed33bb27ebbf',
    ids_lock_hash: 'da508dc7bfd6143cdabd397dd79d25d69bff91c56baebca3d259ace2bd49d70c',
    glyph_manifest_hash: '077de379be107288555c7162ad737f0545fc637d43a2cf085051aed578b4aa8e',
    content_pack_id: 'material.additive.v1',
    lut_hash: '3e30dc003b408eeba866f322afd4f11fb77d1e4e46a60733ba1934fe99a835ba',
    page_atlas_chain_hash: '12729829bc9ff316c042db3891e33591bcba00ed82fd7d192bd50c517c29d8d8',
  };
  const game = {
    GetAppearanceContractJoinV2Json: () => JSON.stringify(contract),
    Join(name, id, max) {
      standin.isReady = 0;
      standin.joins.push({ name, id, max, at: Date.now() });
      return OUT;
    },
    Packet(message) {
      const token = String.fromCharCode(message[0]);
      standin.packets[token] = (standin.packets[token] || 0) + 1;
      if ((token !== 'b' && token !== 'q') || message.length < 12) return;
      standin.isReady = 1;
      Module.HEAPU8.set([4, 0, 'A'.charCodeAt(0), 0, message[2], message[3]], OUT);
      Send();
    },
    GameWorldReady: () => standin.isReady,
    GameAuthoritativeWorldReady: () => standin.isReady,
    Render: () => CELLS,
  };
  const nothing = { string: () => '{}', number: () => 0 };
  Module.cwrap = (name, result) => game[name] || nothing[result] || (() => {});
  Module.preRun.forEach((run) => run());
  setTimeout(Module.onRuntimeInitialized, 0);
})();
