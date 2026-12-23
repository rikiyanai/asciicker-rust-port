// Evaluates `ak.js` with a `Function` that hides the page from the scripts, like
// `akAPI_Prot` in C++ `game_web.cpp`. That prevents accidents, not malice.
(source) => {
    const visible = new Set([
        'console', 'Object', 'Function', 'Array', 'Number', 'Boolean', 'String', 'Symbol', 'Date',
        'Promise', 'RegExp', 'ArrayBuffer', 'Uint8Array', 'Int8Array', 'Uint16Array', 'Int16Array',
        'Uint32Array', 'Int32Array', 'Float32Array', 'Float64Array', 'Uint8ClampedArray',
        'BigUint64Array', 'BigInt64Array', 'DataView', 'Map', 'BigInt', 'Set', 'WeakMap', 'WeakSet',
        'Proxy', 'Reflect', 'FinalizationRegistry', 'WeakRef', 'Error', 'AggregateError',
        'EvalError', 'RangeError', 'ReferenceError', 'SyntaxError', 'TypeError', 'URIError', 'JSON',
        'Math', 'Intl', 'decodeURI', 'decodeURIComponent', 'encodeURI', 'encodeURIComponent',
        'escape', 'unescape', 'eval', 'isFinite', 'isNaN', 'parseFloat', 'parseInt', 'Infinity',
        'NaN', 'undefined',
    ]);
    const hidden = new Set();
    for (let at = window; at !== Object.prototype; at = Object.getPrototypeOf(at)) {
        for (const name of Object.getOwnPropertyNames(at)) {
            if (/^[\w$]+$/.test(name) && !/^\d/.test(name) && !visible.has(name)) hidden.add(name);
        }
    }
    const compile = (...parts) => {
        const body = parts.pop();
        return Function(...parts, ...hidden, `'use strict';\n${body}`);
    };
    return Function('Function', `return (${source})`)(compile);
}
