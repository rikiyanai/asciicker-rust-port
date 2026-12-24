// See ../emscripten.h.
#pragma once
#define EM_TRUE 1
#define EM_FALSE 0
#define EMSCRIPTEN_RESULT_SUCCESS 0
typedef int EMSCRIPTEN_WEBGL_CONTEXT_HANDLE;
typedef struct EmscriptenWebGLContextAttributes {
	int alpha, depth, stencil, antialias, premultipliedAlpha, preserveDrawingBuffer, powerPreference,
		failIfMajorPerformanceCaveat, majorVersion, minorVersion, enableExtensionsByDefault;
} EmscriptenWebGLContextAttributes;
#ifdef __cplusplus
extern "C" {
#endif
void emscripten_webgl_init_context_attributes(EmscriptenWebGLContextAttributes* attributes);
EMSCRIPTEN_WEBGL_CONTEXT_HANDLE emscripten_webgl_create_context(const char* target, const EmscriptenWebGLContextAttributes* attributes);
int emscripten_webgl_make_context_current(EMSCRIPTEN_WEBGL_CONTEXT_HANDLE context);
EMSCRIPTEN_WEBGL_CONTEXT_HANDLE emscripten_webgl_get_current_context(void);
int emscripten_webgl_enable_extension(EMSCRIPTEN_WEBGL_CONTEXT_HANDLE context, const char* name);
#ifdef __cplusplus
}
#endif
