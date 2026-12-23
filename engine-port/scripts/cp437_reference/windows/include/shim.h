// Included before every source of the C++ server when it is built for Windows: the few POSIX calls of
// its socket code, made of Winsock. Listens on 127.0.0.1 only.
#pragma once
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
// Without the names of the graphics interface, which the game uses itself.
#define NOGDI
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <errno.h>
#include <fcntl.h>
#include <direct.h>
#include <io.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/stat.h>
#include <sys/types.h>

#define MSG_NOSIGNAL 0
#define F_GETFL 3
#define F_SETFL 4
#define O_NONBLOCK 0x4000

#ifdef __cplusplus
// Winsock has its own error numbers. A read that took too long is EAGAIN in POSIX.
static inline ssize_t shim_result(int result)
{
	if (result < 0)
	{
		const int error = WSAGetLastError();
		errno = error == WSAEWOULDBLOCK || error == WSAETIMEDOUT ? EAGAIN
			: error == WSAECONNRESET ? ECONNRESET : EIO;
	}
	return result;
}

static inline ssize_t shim_recv(SOCKET s, void* data, size_t size, int flags)
{
	return shim_result(recv(s, (char*)data, (int)size, flags));
}

static inline ssize_t shim_send(SOCKET s, const void* data, size_t size, int flags)
{
	return shim_result(send(s, (const char*)data, (int)size, flags));
}

static inline int shim_poll(struct pollfd* fds, unsigned count, int timeout_ms)
{
	return (int)shim_result(WSAPoll(fds, count, timeout_ms));
}

// Timeouts are milliseconds here and a timeval there.
static inline int shim_setsockopt(SOCKET s, int level, int name, const char* value, int size)
{
	if (level == SOL_SOCKET && (name == SO_RCVTIMEO || name == SO_SNDTIMEO))
	{
		const timeval* time = (const timeval*)value;
		const DWORD ms = (DWORD)(time->tv_sec * 1000 + time->tv_usec / 1000);
		return setsockopt(s, level, name, (const char*)&ms, sizeof ms);
	}
	return setsockopt(s, level, name, value, size);
}

static inline int shim_getaddrinfo(const char* node, const char* port, const addrinfo* hints, addrinfo** out)
{
	return getaddrinfo(node ? node : "127.0.0.1", port, hints, out);
}

// Only used to make sockets non-blocking.
static inline int fcntl(SOCKET s, int command, int flags)
{
	if (command != F_SETFL)
		return 0;
	u_long on = (flags & O_NONBLOCK) != 0;
	return ioctlsocket(s, FIONBIO, &on);
}

// Only used to wake a poll, so the ends must be sockets.
static inline int shim_pipe(int ends[2])
{
	sockaddr_in address = {};
	address.sin_family = AF_INET;
	address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	int size = sizeof address;
	const SOCKET listener = socket(AF_INET, SOCK_STREAM, 0);
	const SOCKET out = socket(AF_INET, SOCK_STREAM, 0);
	SOCKET in = INVALID_SOCKET;
	if (bind(listener, (sockaddr*)&address, size) == 0 && listen(listener, 1) == 0 &&
		getsockname(listener, (sockaddr*)&address, &size) == 0 && connect(out, (sockaddr*)&address, size) == 0)
		in = accept(listener, 0, 0);
	closesocket(listener);
	ends[0] = (int)in;
	ends[1] = (int)out;
	return in == INVALID_SOCKET ? -1 : 0;
}

static inline int shim_mkdir(const char* path, int) { return _mkdir(path); }
static inline int unsetenv(const char* name) { return _putenv_s(name, ""); }

#define recv(s, data, size, flags) shim_recv(s, data, size, flags)
#define send(s, data, size, flags) shim_send(s, data, size, flags)
#define poll(fds, count, timeout) shim_poll(fds, count, timeout)
#define setsockopt(s, level, name, value, size) shim_setsockopt(s, level, name, value, size)
#define getaddrinfo(node, port, hints, out) shim_getaddrinfo(node, port, hints, out)
#define pipe(ends) shim_pipe(ends)
#define mkdir(path, mode) shim_mkdir(path, mode)
#endif
