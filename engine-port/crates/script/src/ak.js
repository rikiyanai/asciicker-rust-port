// The object `ak`. Port of `akAPI_Init` in C++ `game_api.cpp`, without the shared buffer.
//
// `state` holds the values of the game during one call and collects what the script wants.
// The engine is called with one of the functions returned at the end.
(function () {
    'use strict';
    const MOST_LINES = 100, LONGEST_LINE = 1000;
    const MOST_TEXTS = 16;

    // `this` of all scripts: what is stored there is kept.
    const self = {};
    const handlers = { say: null, frame: null };
    const compile = Function, toText = String, round = Math.fround, isFinite = Number.isFinite;
    let state;

    const read = (values, into, start) => {
        for (let i = 0; i < values.length; i++) into[i + (start | 0)] = values[i];
    };
    const number = (value) => {
        value = round(value);
        return isFinite(value) ? value : 0;
    };
    const setHandler = (name, handler) => {
        handlers[name] = typeof handler === 'function' ? handler : null;
        reportHandlers();
    };
    const reportHandlers = () => {
        state.handlesSay = handlers.say !== null;
        state.handlesFrame = handlers.frame !== null;
    };

    const ak = Object.freeze({
        getPos: (into, start) => read(state.pos, into, start),
        getDir: () => state.dir,
        getYaw: () => state.yaw,
        getName: () => state.name,
        getMount: () => state.mount,
        getAction: () => state.action,
        getMoveIntent: (into, start) => read(state.movement, into, start),
        getWater: () => state.water,
        getLight: (into, start) => read(state.light, into, start),
        isGrounded: () => state.isGrounded,

        requestMove(from, start) {
            start |= 0;
            state.movement = [number(from[start]), number(from[start + 1]), number(from[start + 2])];
        },
        requestSay(text) {
            text = toText(text).toWellFormed();
            if (state.said.length < MOST_TEXTS) state.said.push(text);
        },
        requestJump() {
            state.jumps = true;
        },

        onSay: (handler) => setHandler('say', handler),
        onFrame: (handler) => setHandler('frame', handler),
    });

    const akPrint = (...values) => {
        if (state.printed.length > MOST_LINES) return;
        const line = state.printed.length < MOST_LINES
            ? values.map((value) => toText(value)).join(' ')
            : '...';
        state.printed.push(line.slice(0, LONGEST_LINE).toWellFormed());
    };

    // Runs something with the values of the game. What it throws goes to `state.error`.
    const guard = (values, action) => {
        state = values;
        reportHandlers();
        try {
            action();
        } catch (error) {
            state.error = toText(error).slice(0, LONGEST_LINE).toWellFormed();
        }
    };

    return {
        run: (values, script) => guard(values, () => {
            compile('ak', 'akPrint', script).call(self, ak, akPrint);
        }),
        say: (values, text) => guard(values, () => {
            const answer = handlers.say?.call(self, text);
            if (typeof answer === 'boolean') state.isAllowed = answer;
        }),
        frame: (values) => guard(values, () => handlers.frame?.call(self)),
        forget: (name) => { handlers[name] = null; },
    };
})()
