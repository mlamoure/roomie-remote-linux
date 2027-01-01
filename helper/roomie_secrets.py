"""Store one pairing per controller and device via libsecret.

Inside Flatpak libsecret uses the Secret portal and an app-private encrypted
keyring. No access to the user's other keyring items is required.
"""
import ctypes as c
from functools import cache


@cache
def _library():
    lib = c.CDLL("libsecret-1.so.0")
    ptr, string, error = c.c_void_p, c.c_char_p, c.POINTER(c.c_void_p)
    # Declare the fixed part of each variadic function. All attribute lists
    # below consist of string key/value pairs followed by a NULL sentinel.
    for name, result, args in (
        ("secret_schema_new", ptr, [string, c.c_int]),
        ("secret_password_lookup_sync", ptr, [ptr, ptr, error]),
        ("secret_password_store_sync", c.c_int, [ptr, string, string, string, ptr, error]),
        ("secret_password_clear_sync", c.c_int, [ptr, ptr, error]),
        ("secret_password_free", None, [ptr]),
        ("g_error_free", None, [ptr]),
    ):
        fn = getattr(lib, name)
        fn.restype, fn.argtypes = result, args
    schema = lib.secret_schema_new(
        b"io.github.mlamoure.RoomieLinux.AppleTV", 0, b"device", 0, None
    )
    if not schema:
        raise RuntimeError("Could not create pairing schema")
    return lib, schema


def _call(operation, key, *args):
    try:
        lib, schema = _library()
    except OSError:
        raise RuntimeError("Install libsecret to pair an Apple TV") from None
    error = c.c_void_p()
    result = getattr(lib, operation)(
        schema, *args, None, c.byref(error), b"device", key.encode(), None
    )
    if error.value:
        lib.g_error_free(error)
        raise RuntimeError("Unlock the desktop keyring and try again")
    return result


def load(key: str) -> str | None:
    password = _call("secret_password_lookup_sync", key)
    if not password:
        return None
    try:
        return c.string_at(password).decode()
    finally:
        _library()[0].secret_password_free(password)


def save(key: str, value: str) -> None:
    if not _call("secret_password_store_sync", key, None,
                 b"Roomie Linux Apple TV pairing", value.encode()):
        raise RuntimeError("Could not save pairing")


def forget(key: str) -> None:
    _call("secret_password_clear_sync", key)
