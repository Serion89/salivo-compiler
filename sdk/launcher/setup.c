/* "Salivo Setup.exe": runs install.ps1 from the folder this program lives in, in this console window.
   Carries the Salivo icon and version resource (setup.rc). Built by scripts/build_sdk.py. */
#include <windows.h>
#include <stdio.h>
#include <wchar.h>

int wmain(int argc, wchar_t** argv) {
    wchar_t dir[MAX_PATH];
    DWORD n = GetModuleFileNameW(NULL, dir, MAX_PATH);
    if (n == 0 || n >= MAX_PATH) {
        fwprintf(stderr, L"Cannot locate the setup program.\n");
        return 1;
    }
    wchar_t* slash = wcsrchr(dir, L'\\');
    if (slash) *slash = 0;

    wchar_t script[MAX_PATH + 32];
    swprintf(script, MAX_PATH + 32, L"%ls\\install.ps1", dir);
    if (GetFileAttributesW(script) == INVALID_FILE_ATTRIBUTES) {
        MessageBoxW(NULL,
                    L"Extract the whole Salivo SDK zip to a folder first, then run \"Salivo Setup.exe\" from that folder.",
                    L"Salivo Setup", MB_OK | MB_ICONINFORMATION);
        return 1;
    }

    /* Extra arguments (for example -Quiet) are passed through to install.ps1 */
    wchar_t cmd[8192];
    int len = swprintf(cmd, 8192, L"powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"%ls\"", script);
    for (int i = 1; i < argc && len > 0 && len < 8000; i++) {
        len += swprintf(cmd + len, 8192 - len, L" \"%ls\"", argv[i]);
    }

    STARTUPINFOW si = {0};
    PROCESS_INFORMATION pi = {0};
    si.cb = sizeof si;
    if (!CreateProcessW(NULL, cmd, NULL, NULL, FALSE, 0, NULL, dir, &si, &pi)) {
        fwprintf(stderr, L"Could not start PowerShell (error %lu).\n", GetLastError());
        return 1;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 1;
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);

    /* Keep the window open so the result can be read when started by double-click */
    wprintf(L"\nPress Enter to close this window...");
    getwchar();
    return (int)code;
}
