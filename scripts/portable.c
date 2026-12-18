// Cosmopolitan opens its own ZIP resources. The platform build handles all
// project work, including native compiler discovery and process supervision.
#include <cosmo.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
#include "libc/nt/accounting.h"
#include "libc/nt/process.h"
#include "libc/nt/runtime.h"
#include "libc/nt/struct/processinformation.h"
#include "libc/nt/struct/startupinfo.h"
#include "libc/nt/synchronization.h"
#include "libc/str/str.h"

#define BIN "/zip/halo-universal/bin/halo-"

static const char *platform(void) {
    if (IsWindows()) {
        // An emulated x64 launcher sees AMD64 in its environment on Windows Arm.
        uint16_t process, native;
        if (IsWow64Process2(GetCurrentProcess(), &process, &native) && native == 0xaa64) {
            return access(BIN "aarch64-pc-windows-msvc.exe", F_OK) == 0
                ? BIN "aarch64-pc-windows-msvc.exe" : BIN "aarch64-pc-windows-gnullvm.exe";
        }
        return BIN "x86_64-pc-windows-msvc.exe";
    }
    if (IsXnu()) return IsAarch64() ? BIN "aarch64-apple-darwin" : BIN "x86_64-apple-darwin";
    if (IsLinux()) {
        if (getenv("ANDROID_ROOT"))
            return IsAarch64() ? BIN "aarch64-linux-android" : BIN "x86_64-linux-android";
        return IsAarch64() ? BIN "aarch64-unknown-linux-musl" : BIN "x86_64-unknown-linux-musl";
    }
    return NULL;
}

static int unpack(const char *resource, const char *path) {
    int in = open(resource, O_RDONLY);
    if (in == -1) return -1;
    int out = open(path, O_WRONLY | O_CREAT | O_EXCL, 0700);
    if (out == -1) { close(in); return -1; }
    char block[32768];
    ssize_t count;
    while ((count = read(in, block, sizeof(block))) > 0) {
        for (ssize_t offset = 0; offset < count;) {
            ssize_t written = write(out, block + offset, count - offset);
            if (written <= 0) { count = -1; break; }
            offset += written;
        }
        if (count < 0) break;
    }
    close(in);
    return close(out) == 0 && count == 0 ? 0 : -1;
}

// Console Ctrl+C reaches both Windows processes. On Unix a caller can also
// signal just the launcher. Wait for the supervisor to clean up in both cases.
static volatile sig_atomic_t supervisor;
static void interrupted(int sig) {
    if (supervisor > 0) kill(supervisor, sig);
}

// Supply the image path separately. Rebuilding the Windows command line
// from POSIX argv loses nested quotes and trailing backslashes.
static int run_windows(char *program) {
    struct NtStartupInfo startup = {.cb = sizeof(startup)};
    struct NtProcessInformation child;
    char16_t image[PATH_MAX], launcher[PATH_MAX];
    if (program[0] == '/' && program[1] && program[2] == '/') {
        program[0] = program[1];
        program[1] = ':';
    }
    tprecode8to16(image, PATH_MAX, program);
    if (GetModuleFileName(0, launcher, PATH_MAX))
        SetEnvironmentVariable(u"HALO_LAUNCHER", launcher);
    if (!CreateProcess(image, GetCommandLine(), NULL, NULL, 1, 0, NULL, NULL, &startup, &child)) {
        fputs("Halo cannot start the native Windows app.\n", stderr);
        return 1;
    }
    signal(SIGINT, interrupted);
    CloseHandle(child.hThread);
    uint32_t code = 1;
    if (WaitForSingleObject(child.hProcess, UINT32_MAX) == 0)
        GetExitCodeProcess(child.hProcess, &code);
    CloseHandle(child.hProcess);
    return code;
}

int main(int argc, char **argv) {
    (void)argc;
    const char *host = platform();
    if (!host) {
        fputs("Halo cannot run on this operating system.\n", stderr);
        return 1;
    }
    char dir[PATH_MAX-12], program[PATH_MAX];
    int n = snprintf(dir, sizeof(dir), "%s/.halo-stage-XXXXXX", __get_tmpdir());
    if (n < 0 || (size_t)n >= sizeof(dir) || !mkdtemp(dir)) {
        perror("Halo cannot create a private temporary folder");
        return 1;
    }
    snprintf(program, sizeof(program), "%s/halo%s", dir, IsWindows() ? ".exe" : "");
    int code = 1;
    if (unpack(host, program) == -1) {
        perror("Halo cannot prepare the native app");
    } else if (IsWindows()) {
        char copy[PATH_MAX];
        code = run_windows(strcpy(copy, program));
    } else {
        pid_t pid;
        setenv("HALO_LAUNCHER", GetProgramExecutableName(), 1);
        argv[0] = program;
        int error = posix_spawn(&pid, program, NULL, NULL, argv, environ);
        if (error) {
            fprintf(stderr, "Halo cannot start the native app (%s)\n", strerror(error));
        } else {
            supervisor = pid;
            signal(SIGTERM, interrupted);
            signal(SIGHUP, interrupted);
            signal(SIGINT, interrupted);
            int status;
            pid_t result;
            do result = waitpid(pid, &status, 0); while (result == -1 && errno == EINTR);
            supervisor = 0;
            if (result == pid) {
                if (WIFEXITED(status)) code = WEXITSTATUS(status);
                else if (WIFSIGNALED(status)) code = 128 + WTERMSIG(status);
            }
        }
    }
    unlink(program);
    rmdir(dir);
    if (IsWindows()) ExitProcess(code);
    return code;
}
