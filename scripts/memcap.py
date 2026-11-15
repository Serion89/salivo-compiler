# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Run a command inside a Windows Job Object with a memory cap, so a runaway compiler is killed
instead of exhausting system commit (which has crashed the machine). Children inherit the job.

Usage: python scripts/memcap.py <GB per process> <command> [args...]
Prints the peak memory of any process in the job when it finishes.
"""
import ctypes, subprocess, sys
from ctypes import wintypes

k32 = ctypes.WinDLL("kernel32", use_last_error=True)


class IO_COUNTERS(ctypes.Structure):
    _fields_ = [(n, ctypes.c_ulonglong) for n in ("r", "w", "o", "rb", "wb", "ob")]


class BASIC(ctypes.Structure):
    _fields_ = [("PerProcessUserTimeLimit", ctypes.c_longlong), ("PerJobUserTimeLimit", ctypes.c_longlong),
                ("LimitFlags", wintypes.DWORD), ("MinimumWorkingSetSize", ctypes.c_size_t),
                ("MaximumWorkingSetSize", ctypes.c_size_t), ("ActiveProcessLimit", wintypes.DWORD),
                ("Affinity", ctypes.c_size_t), ("PriorityClass", wintypes.DWORD), ("SchedulingClass", wintypes.DWORD)]


class EXTENDED(ctypes.Structure):
    _fields_ = [("Basic", BASIC), ("Io", IO_COUNTERS), ("ProcessMemoryLimit", ctypes.c_size_t),
                ("JobMemoryLimit", ctypes.c_size_t), ("PeakProcessMemoryUsed", ctypes.c_size_t),
                ("PeakJobMemoryUsed", ctypes.c_size_t)]


LIMIT_PROCESS_MEMORY, LIMIT_JOB_MEMORY, KILL_ON_CLOSE, BREAKAWAY_OK = 0x100, 0x200, 0x2000, 0x800
k32.CreateJobObjectW.restype = wintypes.HANDLE
k32.OpenProcess.restype = wintypes.HANDLE


def main():
    gb = float(sys.argv[1])
    cmd = sys.argv[2:]
    job = k32.CreateJobObjectW(None, None)
    info = EXTENDED()
    info.Basic.LimitFlags = LIMIT_PROCESS_MEMORY | LIMIT_JOB_MEMORY | KILL_ON_CLOSE
    info.ProcessMemoryLimit = int(gb * (1 << 30))
    info.JobMemoryLimit = int(gb * 1.5 * (1 << 30))
    if not k32.SetInformationJobObject(job, 9, ctypes.byref(info), ctypes.sizeof(info)):
        sys.exit("SetInformationJobObject failed: %d" % ctypes.get_last_error())
    p = subprocess.Popen(cmd, creationflags=0x4)  # CREATE_SUSPENDED
    h = k32.OpenProcess(0x1F0FFF, False, p.pid)
    if not k32.AssignProcessToJobObject(job, h):
        p.kill()
        sys.exit("AssignProcessToJobObject failed: %d" % ctypes.get_last_error())
    ntdll = ctypes.WinDLL("ntdll")
    ntdll.NtResumeProcess(wintypes.HANDLE(h))
    rc = p.wait()
    k32.QueryInformationJobObject(job, 9, ctypes.byref(info), ctypes.sizeof(info), None)
    print("[memcap] exit=%d peak process %.2f GB, peak job %.2f GB (cap %.1f GB)" % (
        rc, info.PeakProcessMemoryUsed / (1 << 30), info.PeakJobMemoryUsed / (1 << 30), gb), file=sys.stderr)
    sys.exit(rc)


if __name__ == "__main__":
    main()
