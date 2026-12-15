"""This process's memory and per-thread CPU, on Linux and macOS.

Used by ``tools/audit_play.py`` and ``fio-rs/bench/python_fio.py``.
Linux reads ``/proc``. macOS asks Mach through ctypes: ``task_threads`` and
``thread_info`` for CPU per thread, ``task_info`` for resident memory. Any
other platform, or any failure, falls back to what the standard library
gives: the whole process's CPU (``resource.getrusage``) and its peak RSS.
"""
import ctypes
import os
import subprocess
import sys
import threading

LINUX = sys.platform.startswith('linux')
MACOS = sys.platform == 'darwin'


def _rusage():
    try:
        import resource
        return resource.getrusage(resource.RUSAGE_SELF)
    except (ImportError, OSError):
        return None


def peak_rss_mb():
    """The process's peak resident memory, in MB."""
    if LINUX:
        try:
            with open('/proc/self/status') as f:
                for line in f:
                    if line.startswith('VmHWM:'):
                        return int(line.split()[1]) / 1024.0
        except OSError:
            pass
    ru = _rusage()
    if ru is None:
        return 0.0
    # ru_maxrss: kilobytes on Linux, bytes on macOS.
    return ru.ru_maxrss / (1024.0 * 1024.0 if MACOS else 1024.0)


# --- macOS: Mach through ctypes -------------------------------------------

class _TimeValue(ctypes.Structure):
    _fields_ = [('seconds', ctypes.c_int32), ('microseconds', ctypes.c_int32)]


class _ThreadBasicInfo(ctypes.Structure):
    _fields_ = [('user_time', _TimeValue), ('system_time', _TimeValue),
                ('cpu_usage', ctypes.c_int32), ('policy', ctypes.c_int32),
                ('run_state', ctypes.c_int32), ('flags', ctypes.c_int32),
                ('suspend_count', ctypes.c_int32), ('sleep_time', ctypes.c_int32)]


class _ThreadIdentifierInfo(ctypes.Structure):
    _fields_ = [('thread_id', ctypes.c_uint64), ('thread_handle', ctypes.c_uint64),
                ('dispatch_qaddr', ctypes.c_uint64)]


class _MachTaskBasicInfo(ctypes.Structure):
    _fields_ = [('virtual_size', ctypes.c_uint64), ('resident_size', ctypes.c_uint64),
                ('resident_size_max', ctypes.c_uint64), ('user_time', _TimeValue),
                ('system_time', _TimeValue), ('policy', ctypes.c_int32),
                ('suspend_count', ctypes.c_int32)]


_THREAD_BASIC_INFO = 3
_THREAD_IDENTIFIER_INFO = 4
_MACH_TASK_BASIC_INFO = 20
_mach = None


def _libsystem():
    global _mach
    if _mach is None:
        lib = ctypes.CDLL('/usr/lib/libSystem.dylib')
        lib.task_threads.argtypes = [ctypes.c_uint32, ctypes.POINTER(ctypes.POINTER(ctypes.c_uint32)),
                                     ctypes.POINTER(ctypes.c_uint32)]
        lib.thread_info.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_void_p,
                                    ctypes.POINTER(ctypes.c_uint32)]
        lib.task_info.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_void_p,
                                  ctypes.POINTER(ctypes.c_uint32)]
        lib.mach_port_deallocate.argtypes = [ctypes.c_uint32, ctypes.c_uint32]
        lib.vm_deallocate.argtypes = [ctypes.c_uint32, ctypes.c_size_t, ctypes.c_size_t]
        lib.pthread_from_mach_thread_np.argtypes = [ctypes.c_uint32]
        lib.pthread_from_mach_thread_np.restype = ctypes.c_void_p
        lib.pthread_getname_np.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_size_t]
        _mach = lib
    return _mach


def _task():
    return ctypes.c_uint32.in_dll(_libsystem(), 'mach_task_self_').value


def _mac_threads():
    lib, task = _libsystem(), _task()
    names = {t.native_id: t.name for t in threading.enumerate()}
    array = ctypes.POINTER(ctypes.c_uint32)()
    count = ctypes.c_uint32()
    if lib.task_threads(task, ctypes.byref(array), ctypes.byref(count)) != 0:
        raise OSError('task_threads failed')
    out = {}
    try:
        for i in range(count.value):
            port = array[i]
            basic = _ThreadBasicInfo()
            n = ctypes.c_uint32(ctypes.sizeof(basic) // 4)
            if lib.thread_info(port, _THREAD_BASIC_INFO, ctypes.byref(basic), ctypes.byref(n)) == 0:
                ident = _ThreadIdentifierInfo()
                m = ctypes.c_uint32(ctypes.sizeof(ident) // 4)
                tid = port
                if lib.thread_info(port, _THREAD_IDENTIFIER_INFO, ctypes.byref(ident),
                                   ctypes.byref(m)) == 0:
                    tid = ident.thread_id
                name = names.get(tid)
                if name is None:
                    buf = ctypes.create_string_buffer(64)
                    handle = lib.pthread_from_mach_thread_np(port)
                    if handle and lib.pthread_getname_np(handle, buf, 64) == 0:
                        name = buf.value.decode('utf-8', 'replace')
                name = name or 'thread'
                seconds = (basic.user_time.seconds + basic.user_time.microseconds / 1e6
                           + basic.system_time.seconds + basic.system_time.microseconds / 1e6)
                out[tid] = (name, seconds)
            lib.mach_port_deallocate(task, port)
    finally:
        lib.vm_deallocate(task, ctypes.cast(array, ctypes.c_void_p).value or 0,
                          count.value * ctypes.sizeof(ctypes.c_uint32))
    return out


# --- the interface ----------------------------------------------------------

def rss_mb():
    """The process's resident memory now, in MB."""
    if LINUX:
        try:
            with open('/proc/self/statm') as f:
                return int(f.read().split()[1]) * os.sysconf('SC_PAGE_SIZE') / 2**20
        except OSError:
            pass
    if MACOS:
        try:
            info = _MachTaskBasicInfo()
            n = ctypes.c_uint32(ctypes.sizeof(info) // 4)
            if _libsystem().task_info(_task(), _MACH_TASK_BASIC_INFO, ctypes.byref(info),
                                      ctypes.byref(n)) == 0:
                return info.resident_size / 2**20
        except (OSError, AttributeError, ValueError):
            pass
    try:
        out = subprocess.run(['ps', '-o', 'rss=', '-p', str(os.getpid())],
                             stdout=subprocess.PIPE, text=True, timeout=5).stdout
        return int(out.split()[0]) / 1024.0
    except (OSError, ValueError, IndexError, subprocess.SubprocessError):
        return peak_rss_mb()


def thread_cpu():
    """Thread id -> (name, CPU seconds). Where threads cannot be told apart,
    one entry, ``process``, holds the whole process's CPU."""
    if LINUX:
        try:
            names = {t.native_id: t.name for t in threading.enumerate()}
            tick = os.sysconf('SC_CLK_TCK')
            out = {}
            for tid in os.listdir('/proc/self/task'):
                try:
                    with open('/proc/self/task/%s/stat' % tid) as f:
                        parts = f.read().rsplit(')', 1)[1].split()
                    with open('/proc/self/task/%s/comm' % tid) as f:
                        comm = f.read().strip()
                except OSError:
                    continue
                out[int(tid)] = (names.get(int(tid), comm),
                                 (int(parts[11]) + int(parts[12])) / tick)
            return out
        except OSError:
            pass
    if MACOS:
        try:
            return _mac_threads()
        except (OSError, AttributeError, ValueError):
            pass
    ru = _rusage()
    return {0: ('process', (ru.ru_utime + ru.ru_stime) if ru else 0.0)}
