// Records tests/golden/cp437_script/results.json: what the scripts in scripts.json do with
// the JavaScript that the C++ runtime gives to V8, which is also the engine of Node.
//
// Usage: node record_script.mjs RUNTIME_DIR GOLDEN_DIR
//   GOLDEN_DIR  with values.txt from record_script.sh, the answers of `akAPI_Call`
//
// Only this is written again after the C++ sources: the requests in `akAPI_Call`, and
// `akAPI_Exec`, `akAPI_OnSay`, `akAPI_OnFrame` and `akPrint`, which call V8.
import fs from 'node:fs';
import vm from 'node:vm';

const [runtime, golden] = process.argv.slice(2);
const read = (name) => fs.readFileSync(`${runtime}/engine/${name}`, 'latin1');
// The text between `akAPI_Exec(CODE(` and its end.
const embedded = (source) => source.match(/akAPI_Exec\(\s*CODE\(([^]*?)\),\s*-1,\s*true\)/)[1];
const app = read('game_app.cpp');
const literal = (name) => {
    const start = app.indexOf(`static const char* ${name} =`);
    const text = app.slice(start, app.indexOf(';', app.indexOf('"', start)));
    const parts = text.replace(/\/\*[^]*?\*\//g, '').replace(/\/\/.*/g, '').matchAll(/"([^"]*)"/g);
    return [...parts].map((part) => part[1]).join('');
};
const [prefix, suffix] = ['prefix', 'suffix'].map(literal);

const answers = new Map(fs.readFileSync(`${golden}/values.txt`, 'utf8').trim().split(/\r?\n/).map((line) => {
    const [id, bytes] = line.split(' ');
    return [Number(id), Buffer.from(bytes, 'hex')];
}));

function play(steps) {
    const buffer = new ArrayBuffer(65536 + 32);
    const bytes = new Uint8Array(buffer);
    const floats = new Float32Array(buffer);
    const text = () => Buffer.from(bytes.slice(0, bytes.indexOf(0))).toString('utf8');
    const movement = new Float32Array(3);
    let done;
    const context = vm.createContext({
        akAPI_V8AB: buffer,
        akPrint: (...values) => { done.printed.push(values.map(String).join(' ')); },
        akAPI_Call(id) {
            if (id === 12) floats.set(movement);
            else if (id === 13) movement.set(floats.slice(0, 3));
            else if (id === 100) done.said.push(text());
            else if (id === 101) done.jumps = true;
            else bytes.set(answers.get(id));
        },
    }, { microtaskMode: 'afterEvaluate' });
    const run = (source) => {
        try {
            vm.runInContext(source, context);
        } catch (error) {
            done.error = String(error);
        }
    };
    run(embedded(app));
    run(embedded(read('game_api.cpp')));
    const callback = (id) => {
        if (bytes[65536] & 1 << id) run(`akAPI_CB(${id})`);
    };
    return steps.map((step) => {
        done = { printed: [], said: [], jumps: false };
        if (step.run !== undefined) run(prefix + step.run + suffix);
        if (step.frame) callback(2);
        if (step.say !== undefined) {
            bytes.set(Buffer.from(`${step.say}\0`));
            callback(0);
            done.isAllowed = new Int32Array(buffer)[0] !== 0;
        }
        done.movement = [...movement];
        return { ...step, ...done };
    });
}

const games = JSON.parse(fs.readFileSync(`${golden}/scripts.json`, 'utf8'));
const lines = games.map((steps) => play(steps).map((step) => `  ${JSON.stringify(step)}`).join(',\n'));
fs.writeFileSync(`${golden}/results.json`, `[[\n${lines.join('\n], [\n')}\n]]\n`);
