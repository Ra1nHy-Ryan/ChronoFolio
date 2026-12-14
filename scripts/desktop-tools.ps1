# Native helpers shared by isolated DPI, hotkey and input-method checks.
if (-not ('Smoke.DesktopProbe' -as [type])) {
    Add-Type -Namespace Smoke -Name DesktopProbe -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError=true)]
static extern bool RegisterHotKey(IntPtr window, int id, uint modifiers, uint key);
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError=true)]
static extern bool UnregisterHotKey(IntPtr window, int id);
[System.Runtime.InteropServices.DllImport("user32.dll")]
public static extern uint GetDpiForWindow(IntPtr window);
[System.Runtime.InteropServices.DllImport("user32.dll")]
static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
[System.Runtime.InteropServices.DllImport("user32.dll")]
public static extern bool SetWindowPos(IntPtr window,IntPtr after,int x,int y,int width,int height,uint flags);
[System.Runtime.InteropServices.DllImport("user32.dll")]
static extern bool EnumDisplayMonitors(IntPtr dc,IntPtr clip, MonitorCallback callback, IntPtr data);
[System.Runtime.InteropServices.DllImport("user32.dll")]
static extern bool GetWindowRect(IntPtr window, out Rectangle rect);
[System.Runtime.InteropServices.DllImport("user32.dll")]
static extern bool GetClientRect(IntPtr window, out Rectangle rect);
[System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)]
public struct Rectangle {public int X,Y,Right,Bottom;}
private delegate bool MonitorCallback(IntPtr monitor,IntPtr dc,ref Rectangle rect,IntPtr data);
public static Rectangle[] Displays() {
    var original = SetThreadDpiAwarenessContext((IntPtr)(-4));
    try {
    var displays = new System.Collections.Generic.List<Rectangle>();
    MonitorCallback cb = (IntPtr mon,IntPtr dc,ref Rectangle rect,IntPtr data) => {displays.Add(rect); return true;};
    if(!EnumDisplayMonitors(IntPtr.Zero,IntPtr.Zero,cb,IntPtr.Zero)) throw new Exception("Displays");
    return displays.ToArray();
    } finally {SetThreadDpiAwarenessContext(original);}
}
public static void Resize(IntPtr hwnd, int width, int height, Rectangle display) {
    var original = SetThreadDpiAwarenessContext((IntPtr)(-4));
    try {
    Rectangle outer, client;
    if(!GetWindowRect(hwnd,out outer) || !GetClientRect(hwnd,out client))throw new Exception("Missing window bounds");
    double scale=GetDpiForWindow(hwnd)/96.0;
    int w=(int)Math.Ceiling(width*scale)+outer.Right-outer.X-client.Right;
    int h=(int)Math.Ceiling(height*scale)+outer.Bottom-outer.Y-client.Bottom;
    if(!SetWindowPos(hwnd,IntPtr.Zero,display.X+4,display.Y+4,w,h,0x0014))throw new Exception("Resize failed");
    } finally {SetThreadDpiAwarenessContext(original);}
}
public static bool Reserve(int digit) {
    if(RegisterHotKey(IntPtr.Zero,0x4510+digit,0x4007,(uint)(0x30+digit)))return true;
    int error=System.Runtime.InteropServices.Marshal.GetLastWin32Error();
    if(error!=1409)throw new System.ComponentModel.Win32Exception(error);
    return false;
}
public static void Release(int digit) {
    if(!UnregisterHotKey(IntPtr.Zero,0x4510+digit))throw new System.ComponentModel.Win32Exception();
}
public static bool Available(int digit) {
    if(!Reserve(digit))return false;
    Release(digit);
    return true;
}
'@
}
