// Which system WinDM runs on (Linux version, 2026-12-20), for the few words that name the system. WebKitGTK's user
// agent on Linux says "Linux"; WebView2's on Windows says "Windows NT". Windows keeps every word as it was.
export const IS_LINUX = /Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent);

/** `windows` on Windows, `linux` on Linux. */
export const bySystem = <T,>(windows: T, linux: T): T => (IS_LINUX ? linux : windows);
