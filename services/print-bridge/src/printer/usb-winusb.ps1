param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('detect', 'http', 'print_spooler')]
    [string]$Action,

    [string]$RequestFile = ''
)

$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing

$hpWinUsbTypeDef = @'
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

namespace Ekalliptus.UsbBridge
{
    public sealed class WinUsbHttpResult
    {
        public bool Ok;
        public int Status;
        public Dictionary<string, string> Headers;
        public byte[] Body;
        public string Error;
    }

    public static class WinUsbClient
    {
        private const uint DIGCF_PRESENT = 0x00000002;
        private const uint DIGCF_DEVICEINTERFACE = 0x00000010;
        private const uint GENERIC_READ = 0x80000000;
        private const uint GENERIC_WRITE = 0x40000000;
        private const uint FILE_SHARE_READ = 0x00000001;
        private const uint FILE_SHARE_WRITE = 0x00000002;
        private const uint OPEN_EXISTING = 3;
        private const uint FILE_FLAG_OVERLAPPED = 0x40000000;
        private const int ERROR_IO_PENDING = 997;
        private const uint PIPE_TRANSFER_TIMEOUT = 0x03;

        private static readonly IntPtr INVALID_HANDLE_VALUE = new IntPtr(-1);

        [StructLayout(LayoutKind.Sequential)]
        private struct SP_DEVICE_INTERFACE_DATA
        {
            public int cbSize;
            public Guid InterfaceClassGuid;
            public int Flags;
            public IntPtr Reserved;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct USB_INTERFACE_DESCRIPTOR
        {
            public byte bLength;
            public byte bDescriptorType;
            public byte bInterfaceNumber;
            public byte bAlternateSetting;
            public byte bNumEndpoints;
            public byte bInterfaceClass;
            public byte bInterfaceSubClass;
            public byte bInterfaceProtocol;
            public byte iInterface;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct WINUSB_PIPE_INFORMATION
        {
            public int PipeType;
            public byte PipeId;
            public ushort MaximumPacketSize;
            public byte Interval;
        }

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr SetupDiGetClassDevs(
            ref Guid ClassGuid,
            IntPtr Enumerator,
            IntPtr hwndParent,
            uint Flags);

        [DllImport("setupapi.dll", SetLastError = true)]
        private static extern bool SetupDiEnumDeviceInterfaces(
            IntPtr DeviceInfoSet,
            IntPtr DeviceInfoData,
            ref Guid InterfaceClassGuid,
            uint MemberIndex,
            ref SP_DEVICE_INTERFACE_DATA DeviceInterfaceData);

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool SetupDiGetDeviceInterfaceDetail(
            IntPtr DeviceInfoSet,
            ref SP_DEVICE_INTERFACE_DATA DeviceInterfaceData,
            IntPtr DeviceInterfaceDetailData,
            int DeviceInterfaceDetailDataSize,
            out int RequiredSize,
            IntPtr DeviceInfoData);

        [DllImport("setupapi.dll", SetLastError = true)]
        private static extern bool SetupDiDestroyDeviceInfoList(IntPtr DeviceInfoSet);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr CreateFile(
            string lpFileName,
            uint dwDesiredAccess,
            uint dwShareMode,
            IntPtr lpSecurityAttributes,
            uint dwCreationDisposition,
            uint dwFlagsAndAttributes,
            IntPtr hTemplateFile);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool CloseHandle(IntPtr hObject);

        [DllImport("winusb.dll", SetLastError = true)]
        private static extern bool WinUsb_Initialize(IntPtr DeviceHandle, out IntPtr InterfaceHandle);

        [DllImport("winusb.dll", SetLastError = true)]
        private static extern bool WinUsb_Free(IntPtr InterfaceHandle);

        [DllImport("winusb.dll", SetLastError = true)]
        private static extern bool WinUsb_QueryInterfaceSettings(
            IntPtr InterfaceHandle,
            byte AlternateInterfaceNumber,
            out USB_INTERFACE_DESCRIPTOR UsbAltInterfaceDescriptor);

        [DllImport("winusb.dll", SetLastError = true)]
        private static extern bool WinUsb_QueryPipe(
            IntPtr InterfaceHandle,
            byte AlternateInterfaceNumber,
            byte PipeIndex,
            out WINUSB_PIPE_INFORMATION PipeInformation);

        [DllImport("winusb.dll", SetLastError = true)]
        private static extern bool WinUsb_SetPipePolicy(
            IntPtr InterfaceHandle,
            byte PipeID,
            uint PolicyType,
            uint ValueLength,
            ref uint Value);

        [DllImport("winusb.dll", SetLastError = true)]
        private static extern bool WinUsb_WritePipe(
            IntPtr InterfaceHandle,
            byte PipeID,
            byte[] Buffer,
            uint BufferLength,
            out uint LengthTransferred,
            ref NativeOverlapped Overlapped);

        [DllImport("winusb.dll", SetLastError = true)]
        private static extern bool WinUsb_ReadPipe(
            IntPtr InterfaceHandle,
            byte PipeID,
            byte[] Buffer,
            uint BufferLength,
            out uint LengthTransferred,
            ref NativeOverlapped Overlapped);

        [DllImport("winusb.dll", SetLastError = true)]
        private static extern bool WinUsb_GetOverlappedResult(
            IntPtr InterfaceHandle,
            ref NativeOverlapped lpOverlapped,
            out uint lpNumberOfBytesTransferred,
            bool bWait);

        public static Bitmap BitmapFromRawPixels(string rawPath, int width, int height, bool grayscale)
        {
            byte[] src = File.ReadAllBytes(rawPath);
            int expected = width * height * (grayscale ? 1 : 3);
            if (src.Length < expected)
            {
                throw new InvalidOperationException("Ukuran file raw halaman tidak lengkap.");
            }
            Bitmap bmp = new Bitmap(width, height, PixelFormat.Format24bppRgb);
            Rectangle rect = new Rectangle(0, 0, width, height);
            BitmapData data = bmp.LockBits(rect, ImageLockMode.WriteOnly, PixelFormat.Format24bppRgb);
            try
            {
                int stride = Math.Abs(data.Stride);
                byte[] dst = new byte[stride * height];
                int bpp = grayscale ? 1 : 3;
                for (int y = 0; y < height; y++)
                {
                    int srcRow = y * width * bpp;
                    int dstRow = y * stride;
                    for (int x = 0; x < width; x++)
                    {
                        int d = dstRow + x * 3;
                        if (grayscale)
                        {
                            byte v = src[srcRow + x];
                            dst[d] = v;
                            dst[d + 1] = v;
                            dst[d + 2] = v;
                        }
                        else
                        {
                            int s = srcRow + x * 3;
                            dst[d] = src[s + 2];
                            dst[d + 1] = src[s + 1];
                            dst[d + 2] = src[s];
                        }
                    }
                }
                Marshal.Copy(dst, 0, data.Scan0, dst.Length);
                return bmp;
            }
            catch
            {
                bmp.Dispose();
                throw;
            }
            finally
            {
                bmp.UnlockBits(data);
            }
        }

        public static string[] FindHpWinUsbPaths()
        {
            var guid = new Guid("AFB4B8B5-6712-4AF4-9C8E-127A201138D7");
            var list = new List<string>();
            IntPtr devInfo = SetupDiGetClassDevs(ref guid, IntPtr.Zero, IntPtr.Zero, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
            if (devInfo == INVALID_HANDLE_VALUE)
            {
                return list.ToArray();
            }

            try
            {
                uint index = 0;
                while (true)
                {
                    SP_DEVICE_INTERFACE_DATA ifaceData = new SP_DEVICE_INTERFACE_DATA();
                    ifaceData.cbSize = Marshal.SizeOf(typeof(SP_DEVICE_INTERFACE_DATA));
                    if (!SetupDiEnumDeviceInterfaces(devInfo, IntPtr.Zero, ref guid, index, ref ifaceData))
                    {
                        break;
                    }
                    index++;

                    int requiredSize = 0;
                    SetupDiGetDeviceInterfaceDetail(devInfo, ref ifaceData, IntPtr.Zero, 0, out requiredSize, IntPtr.Zero);
                    if (requiredSize <= 0)
                    {
                        continue;
                    }

                    IntPtr detailBuffer = Marshal.AllocHGlobal(requiredSize);
                    try
                    {
                        Marshal.WriteInt32(detailBuffer, IntPtr.Size == 8 ? 8 : 6);
                        int ignoredSize = 0;
                        if (SetupDiGetDeviceInterfaceDetail(devInfo, ref ifaceData, detailBuffer, requiredSize, out ignoredSize, IntPtr.Zero))
                        {
                            IntPtr stringPtr = new IntPtr(detailBuffer.ToInt64() + 4);
                            string path = Marshal.PtrToStringUni(stringPtr);
                            if (!string.IsNullOrEmpty(path))
                            {
                                string upper = path.ToUpperInvariant();
                                if (upper.Contains("VID_03F0") && upper.Contains("PID_4454"))
                                {
                                    list.Add(path);
                                }
                            }
                        }
                    }
                    finally
                    {
                        Marshal.FreeHGlobal(detailBuffer);
                    }
                }
            }
            finally
            {
                SetupDiDestroyDeviceInfoList(devInfo);
            }

            return list.ToArray();
        }

        private static uint WriteSync(IntPtr usbHandle, byte pipeOut, byte[] data, int offset, int count)
        {
            byte[] slice = new byte[count];
            Buffer.BlockCopy(data, offset, slice, 0, count);
            using (ManualResetEvent evt = new ManualResetEvent(false))
            {
                NativeOverlapped ov = new NativeOverlapped();
                ov.EventHandle = evt.SafeWaitHandle.DangerousGetHandle();
                uint written = 0;
                bool ok = WinUsb_WritePipe(usbHandle, pipeOut, slice, (uint)count, out written, ref ov);
                if (!ok)
                {
                    int err = Marshal.GetLastWin32Error();
                    if (err != ERROR_IO_PENDING)
                    {
                        throw new InvalidOperationException("WinUsb_WritePipe failed with Win32 error " + err);
                    }
                    if (!WinUsb_GetOverlappedResult(usbHandle, ref ov, out written, true))
                    {
                        throw new InvalidOperationException("WinUsb_GetOverlappedResult(write) failed with Win32 error " + Marshal.GetLastWin32Error());
                    }
                }
                return written;
            }
        }

        private static int ReadSync(IntPtr usbHandle, byte pipeIn, byte[] buffer)
        {
            using (ManualResetEvent evt = new ManualResetEvent(false))
            {
                NativeOverlapped ov = new NativeOverlapped();
                ov.EventHandle = evt.SafeWaitHandle.DangerousGetHandle();
                uint read = 0;
                bool ok = WinUsb_ReadPipe(usbHandle, pipeIn, buffer, (uint)buffer.Length, out read, ref ov);
                if (!ok)
                {
                    int err = Marshal.GetLastWin32Error();
                    if (err == ERROR_IO_PENDING)
                    {
                        if (!WinUsb_GetOverlappedResult(usbHandle, ref ov, out read, true))
                        {
                            int ovErr = Marshal.GetLastWin32Error();
                            if (ovErr == 121 || ovErr == 995)
                            {
                                return -1;
                            }
                            throw new InvalidOperationException("WinUsb_GetOverlappedResult(read) failed with Win32 error " + ovErr);
                        }
                        return (int)read;
                    }
                    if (err == 121 || err == 995)
                    {
                        return -1;
                    }
                    throw new InvalidOperationException("WinUsb_ReadPipe failed with Win32 error " + err);
                }
                return (int)read;
            }
        }

        public static WinUsbHttpResult SendHttpOverUsb(
            string method,
            string requestPath,
            Dictionary<string, string> headers,
            byte[] body,
            int timeoutMs)
        {
            string[] paths = FindHpWinUsbPaths();
            if (paths.Length == 0)
            {
                return new WinUsbHttpResult
                {
                    Ok = false,
                    Status = 0,
                    Headers = new Dictionary<string, string>(),
                    Body = new byte[0],
                    Error = "Perangkat USB HP Smart Tank 583 (WinUSB) tidak terdeteksi.",
                };
            }

            string lastError = "Gagal berkomunikasi via WinUSB.";
            foreach (string devicePath in paths)
            {
                IntPtr fileHandle = INVALID_HANDLE_VALUE;
                IntPtr usbHandle = IntPtr.Zero;
                try
                {
                    fileHandle = CreateFile(
                        devicePath,
                        GENERIC_READ | GENERIC_WRITE,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        IntPtr.Zero,
                        OPEN_EXISTING,
                        FILE_FLAG_OVERLAPPED,
                        IntPtr.Zero);
                    if (fileHandle == INVALID_HANDLE_VALUE)
                    {
                        lastError = "CreateFile gagal dengan error " + Marshal.GetLastWin32Error();
                        continue;
                    }
                    if (!WinUsb_Initialize(fileHandle, out usbHandle))
                    {
                        lastError = "WinUsb_Initialize gagal dengan error " + Marshal.GetLastWin32Error();
                        continue;
                    }

                    USB_INTERFACE_DESCRIPTOR ifaceDesc;
                    if (!WinUsb_QueryInterfaceSettings(usbHandle, 0, out ifaceDesc))
                    {
                        lastError = "WinUsb_QueryInterfaceSettings gagal.";
                        continue;
                    }

                    byte pipeIn = 0;
                    byte pipeOut = 0;
                    for (byte idx = 0; idx < ifaceDesc.bNumEndpoints; idx++)
                    {
                        WINUSB_PIPE_INFORMATION pipe;
                        if (WinUsb_QueryPipe(usbHandle, 0, idx, out pipe) && pipe.PipeType == 2)
                        {
                            if ((pipe.PipeId & 0x80) != 0 && pipeIn == 0) pipeIn = pipe.PipeId;
                            else if ((pipe.PipeId & 0x80) == 0 && pipeOut == 0) pipeOut = pipe.PipeId;
                        }
                    }

                    if (pipeIn == 0 || pipeOut == 0)
                    {
                        lastError = "Endpoint bulk IN/OUT WinUSB tidak lengkap.";
                        continue;
                    }

                    uint policyTimeout = (uint)Math.Max(2000, timeoutMs);
                    WinUsb_SetPipePolicy(usbHandle, pipeIn, PIPE_TRANSFER_TIMEOUT, 4, ref policyTimeout);
                    WinUsb_SetPipePolicy(usbHandle, pipeOut, PIPE_TRANSFER_TIMEOUT, 4, ref policyTimeout);

                    StringBuilder headerBuilder = new StringBuilder();
                    headerBuilder.Append(string.Format("{0} {1} HTTP/1.1\r\n", method, requestPath));
                    headerBuilder.Append("Host: localhost\r\n");
                    headerBuilder.Append("Connection: close\r\n");
                    bool hasContentLength = false;
                    if (headers != null)
                    {
                        foreach (KeyValuePair<string, string> kv in headers)
                        {
                            if (string.Equals(kv.Key, "Content-Length", StringComparison.OrdinalIgnoreCase))
                            {
                                hasContentLength = true;
                            }
                            if (string.Equals(kv.Key, "Host", StringComparison.OrdinalIgnoreCase) ||
                                string.Equals(kv.Key, "Connection", StringComparison.OrdinalIgnoreCase))
                            {
                                continue;
                            }
                            headerBuilder.Append(kv.Key).Append(": ").Append(kv.Value).Append("\r\n");
                        }
                    }
                    int bodyLen = body != null ? body.Length : 0;
                    if (!hasContentLength && bodyLen > 0)
                    {
                        headerBuilder.Append("Content-Length: ").Append(bodyLen).Append("\r\n");
                    }
                    headerBuilder.Append("\r\n");

                    byte[] headBytes = Encoding.ASCII.GetBytes(headerBuilder.ToString());
                    byte[] payload = new byte[headBytes.Length + bodyLen];
                    Buffer.BlockCopy(headBytes, 0, payload, 0, headBytes.Length);
                    if (bodyLen > 0)
                    {
                        Buffer.BlockCopy(body, 0, payload, headBytes.Length, bodyLen);
                    }

                    int sentTotal = 0;
                    while (sentTotal < payload.Length)
                    {
                        int chunk = Math.Min(65536, payload.Length - sentTotal);
                        uint wrote = WriteSync(usbHandle, pipeOut, payload, sentTotal, chunk);
                        if (wrote == 0) throw new InvalidOperationException("WinUSB menulis 0 byte.");
                        sentTotal += (int)wrote;
                    }

                    using (MemoryStream responseStream = new MemoryStream())
                    {
                        byte[] readBuf = new byte[16384];
                        int headerEnd = -1;
                        int expectedContentLength = -1;
                        bool isChunked = false;

                        while (true)
                        {
                            int n = ReadSync(usbHandle, pipeIn, readBuf);
                            if (n <= 0) break;
                            responseStream.Write(readBuf, 0, n);
                            byte[] current = responseStream.ToArray();
                            if (headerEnd < 0)
                            {
                                headerEnd = FindHeaderTerminator(current);
                                if (headerEnd >= 0)
                                {
                                    string headerText = Encoding.ASCII.GetString(current, 0, headerEnd);
                                    expectedContentLength = ParseContentLength(headerText);
                                    isChunked = headerText.IndexOf("Transfer-Encoding: chunked", StringComparison.OrdinalIgnoreCase) >= 0;
                                }
                            }
                            if (headerEnd >= 0)
                            {
                                int bodyStart = headerEnd + 4;
                                if (expectedContentLength >= 0 && current.Length - bodyStart >= expectedContentLength)
                                {
                                    break;
                                }
                                if (isChunked && HasChunkTerminator(current, bodyStart))
                                {
                                    break;
                                }
                            }
                        }

                        byte[] raw = responseStream.ToArray();
                        if (raw.Length == 0)
                        {
                            lastError = "Tidak ada respons HTTP dari antarmuka USB.";
                            continue;
                        }
                        return ParseHttpResponse(raw);
                    }
                }
                catch (Exception ex)
                {
                    lastError = ex.Message;
                }
                finally
                {
                    if (usbHandle != IntPtr.Zero) WinUsb_Free(usbHandle);
                    if (fileHandle != INVALID_HANDLE_VALUE && fileHandle != IntPtr.Zero) CloseHandle(fileHandle);
                }
            }

            return new WinUsbHttpResult
            {
                Ok = false,
                Status = 0,
                Headers = new Dictionary<string, string>(),
                Body = new byte[0],
                Error = lastError,
            };
        }

        private static int FindHeaderTerminator(byte[] buf)
        {
            for (int i = 0; i <= buf.Length - 4; i++)
            {
                if (buf[i] == 13 && buf[i + 1] == 10 && buf[i + 2] == 13 && buf[i + 3] == 10)
                {
                    return i;
                }
            }
            return -1;
        }

        private static int ParseContentLength(string headerText)
        {
            string[] lines = headerText.Split(new[] { "\r\n" }, StringSplitOptions.RemoveEmptyEntries);
            foreach (string line in lines)
            {
                if (line.StartsWith("Content-Length:", StringComparison.OrdinalIgnoreCase))
                {
                    int val;
                    if (int.TryParse(line.Substring("Content-Length:".Length).Trim(), out val))
                    {
                        return val;
                    }
                }
            }
            return -1;
        }

        private static bool HasChunkTerminator(byte[] buf, int offset)
        {
            byte[] marker = Encoding.ASCII.GetBytes("0\r\n\r\n");
            for (int i = Math.Max(0, offset); i <= buf.Length - marker.Length; i++)
            {
                bool match = true;
                for (int j = 0; j < marker.Length; j++)
                {
                    if (buf[i + j] != marker[j])
                    {
                        match = false;
                        break;
                    }
                }
                if (match) return true;
            }
            return false;
        }

        private static byte[] DecodeChunkedBody(byte[] buf, int offset)
        {
            using (MemoryStream decoded = new MemoryStream())
            {
                int pos = offset;
                while (pos < buf.Length)
                {
                    int lineEnd = -1;
                    for (int i = pos; i <= buf.Length - 2; i++)
                    {
                        if (buf[i] == 13 && buf[i + 1] == 10)
                        {
                            lineEnd = i;
                            break;
                        }
                    }
                    if (lineEnd < 0) break;
                    string sizeHex = Encoding.ASCII.GetString(buf, pos, lineEnd - pos).Split(';')[0].Trim();
                    int chunkLen;
                    if (!int.TryParse(sizeHex, System.Globalization.NumberStyles.HexNumber, null, out chunkLen))
                    {
                        break;
                    }
                    pos = lineEnd + 2;
                    if (chunkLen == 0) break;
                    int copyLen = Math.Min(chunkLen, buf.Length - pos);
                    decoded.Write(buf, pos, copyLen);
                    pos += copyLen + 2;
                }
                return decoded.ToArray();
            }
        }

        private static WinUsbHttpResult ParseHttpResponse(byte[] raw)
        {
            int headerEnd = FindHeaderTerminator(raw);
            if (headerEnd < 0)
            {
                return new WinUsbHttpResult
                {
                    Ok = false,
                    Status = 0,
                    Headers = new Dictionary<string, string>(),
                    Body = raw,
                    Error = "Header HTTP USB tidak lengkap.",
                };
            }

            string headerText = Encoding.ASCII.GetString(raw, 0, headerEnd);
            string[] lines = headerText.Split(new[] { "\r\n" }, StringSplitOptions.RemoveEmptyEntries);
            int status = 0;
            if (lines.Length > 0)
            {
                string[] parts = lines[0].Split(' ');
                if (parts.Length >= 2)
                {
                    int.TryParse(parts[1], out status);
                }
            }

            Dictionary<string, string> headers = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            bool chunked = false;
            int contentLength = -1;
            for (int i = 1; i < lines.Length; i++)
            {
                int colon = lines[i].IndexOf(':');
                if (colon > 0)
                {
                    string k = lines[i].Substring(0, colon).Trim();
                    string v = lines[i].Substring(colon + 1).Trim();
                    headers[k] = v;
                    if (string.Equals(k, "Transfer-Encoding", StringComparison.OrdinalIgnoreCase) &&
                        v.IndexOf("chunked", StringComparison.OrdinalIgnoreCase) >= 0)
                    {
                        chunked = true;
                    }
                    if (string.Equals(k, "Content-Length", StringComparison.OrdinalIgnoreCase))
                    {
                        int.TryParse(v, out contentLength);
                    }
                }
            }

            int bodyOffset = headerEnd + 4;
            byte[] bodyBytes;
            if (chunked)
            {
                bodyBytes = DecodeChunkedBody(raw, bodyOffset);
            }
            else if (contentLength >= 0 && raw.Length - bodyOffset >= contentLength)
            {
                bodyBytes = new byte[contentLength];
                Buffer.BlockCopy(raw, bodyOffset, bodyBytes, 0, contentLength);
            }
            else
            {
                int rem = Math.Max(0, raw.Length - bodyOffset);
                bodyBytes = new byte[rem];
                if (rem > 0) Buffer.BlockCopy(raw, bodyOffset, bodyBytes, 0, rem);
            }

            return new WinUsbHttpResult
            {
                Ok = status >= 200 && status < 400,
                Status = status,
                Headers = headers,
                Body = bodyBytes,
                Error = status >= 400 ? ("HTTP " + status) : "",
            };
        }
    }
}
'@

if (-not ([System.Management.Automation.PSTypeName]'Ekalliptus.UsbBridge.WinUsbClient').Type) {
    Add-Type -TypeDefinition $hpWinUsbTypeDef -ReferencedAssemblies System.Drawing
}

if ($Action -eq 'detect') {
    $winUsbPaths = @([Ekalliptus.UsbBridge.WinUsbClient]::FindHpWinUsbPaths())
    $presentPnp = @(Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue | Where-Object {
        $_.InstanceId -match 'VID_03F0.*PID_4454'
    })
    $usbPrinter = Get-Printer -ErrorAction SilentlyContinue | Where-Object {
        ($_.PortName -like 'USB*' -and ($_.Name -like '*HP*580*' -or $_.Name -like '*Smart Tank*'))
    } | Select-Object -First 1

    $winUsbAvailable = $winUsbPaths.Count -gt 0
    $connected = $winUsbAvailable -or ($presentPnp.Count -gt 0)
    $deviceName = if ($usbPrinter) {
        [string]$usbPrinter.Name
    } elseif ($presentPnp.Count -gt 0 -and $presentPnp[0].FriendlyName) {
        [string]$presentPnp[0].FriendlyName
    } else {
        'HP Smart Tank 580-590 series'
    }

    $result = [ordered]@{
        connected        = [bool]$connected
        vid              = '03F0'
        pid              = '4454'
        device_name      = $deviceName
        port_name        = if ($usbPrinter) { [string]$usbPrinter.PortName } else { $null }
        spooler_queue    = if ($usbPrinter) { [string]$usbPrinter.Name } else { $null }
        winusb_available = [bool]$winUsbAvailable
        winusb_path      = if ($winUsbAvailable) { [string]$winUsbPaths[0] } else { $null }
    }
    $result | ConvertTo-Json -Compress
    exit 0
}

if ([string]::IsNullOrWhiteSpace($RequestFile) -or -not (Test-Path -LiteralPath $RequestFile)) {
    [ordered]@{ ok = $false; status = 0; error = 'RequestFile tidak ditemukan.' } | ConvertTo-Json -Compress
    exit 1
}

$reqJson = Get-Content -LiteralPath $RequestFile -Raw -Encoding UTF8 | ConvertFrom-Json

if ($Action -eq 'http') {
    $headersDict = New-Object 'System.Collections.Generic.Dictionary[System.String,System.String]'
    if ($reqJson.headers) {
        foreach ($prop in $reqJson.headers.PSObject.Properties) {
            if ($null -ne $prop.Value) {
                $headersDict[$prop.Name] = [string]$prop.Value
            }
        }
    }
    $bodyBytes = if ($reqJson.bodyBase64) {
        [Convert]::FromBase64String([string]$reqJson.bodyBase64)
    } else {
        New-Object byte[] 0
    }
    $timeout = if ($reqJson.timeoutMs) { [int]$reqJson.timeoutMs } else { 15000 }
    $method = if ($reqJson.method) { [string]$reqJson.method } else { 'GET' }
    $reqPath = if ($reqJson.path) { [string]$reqJson.path } else { '/' }

    $res = [Ekalliptus.UsbBridge.WinUsbClient]::SendHttpOverUsb($method, $reqPath, $headersDict, $bodyBytes, $timeout)
    $bodyOut = if ($res.Body -and $res.Body.Length -gt 0) { [Convert]::ToBase64String($res.Body) } else { '' }
    $out = [ordered]@{
        ok         = [bool]$res.Ok
        status     = [int]$res.Status
        headers    = $res.Headers
        bodyBase64 = $bodyOut
        error      = [string]$res.Error
    }
    $out | ConvertTo-Json -Depth 4 -Compress
    exit 0
}

if ($Action -eq 'print_spooler') {
    $printerName = [string]$reqJson.printerName
    if ([string]::IsNullOrWhiteSpace($printerName)) {
        $usbPrinter = Get-Printer -ErrorAction SilentlyContinue | Where-Object {
            ($_.PortName -like 'USB*' -and ($_.Name -like '*HP*580*' -or $_.Name -like '*Smart Tank*'))
        } | Select-Object -First 1
        if ($usbPrinter) { $printerName = [string]$usbPrinter.Name }
    }
    if ([string]::IsNullOrWhiteSpace($printerName)) {
        [ordered]@{ ok = $false; error = 'Antrean USB Windows HP Smart Tank tidak ditemukan.' } | ConvertTo-Json -Compress
        exit 0
    }

    $pagesDir = [string]$reqJson.renderedPagesDir
    $pageFiles = @()
    if (-not [string]::IsNullOrWhiteSpace($pagesDir) -and (Test-Path -LiteralPath $pagesDir)) {
        $pageFiles = @(Get-ChildItem -LiteralPath $pagesDir | Where-Object { $_.Extension -in '.raw', '.png', '.bmp', '.jpg' } | Sort-Object Name)
    }
    if ($pageFiles.Count -eq 0) {
        [ordered]@{ ok = $false; error = 'Tidak ada halaman untuk dicetak via USB spooler.' } | ConvertTo-Json -Compress
        exit 0
    }

    $widthPx = if ($reqJson.widthPx) { [int]$reqJson.widthPx } else { 2480 }
    $heightPx = if ($reqJson.heightPx) { [int]$reqJson.heightPx } else { 3508 }
    $isGrayscale = ([string]$reqJson.colorMode -eq 'mono' -or [string]$reqJson.colorMode -eq 'sgray' -or [string]$reqJson.colorMode -eq 'monochrome')

    $doc = New-Object System.Drawing.Printing.PrintDocument
    $doc.PrinterSettings.PrinterName = $printerName
    $doc.PrinterSettings.Copies = [int16]([Math]::Max(1, [Math]::Min(99, [int]$reqJson.copies)))
    $doc.DefaultPageSettings.Color = (-not $isGrayscale)
    if ([string]$reqJson.orientation -eq 'landscape') {
        $doc.DefaultPageSettings.Landscape = $true
    }
    if (-not [string]::IsNullOrWhiteSpace([string]$reqJson.jobName)) {
        $doc.DocumentName = [string]$reqJson.jobName
    }

    $script:pageIndex = 0
    $printHandler = [System.Drawing.Printing.PrintPageEventHandler]{
        param($sender, $e)
        $item = $pageFiles[$script:pageIndex]
        $bmp = if ($item.Extension -eq '.raw') {
            [Ekalliptus.UsbBridge.WinUsbClient]::BitmapFromRawPixels($item.FullName, $widthPx, $heightPx, $isGrayscale)
        } else {
            [System.Drawing.Image]::FromFile($item.FullName)
        }
        try {
            $e.Graphics.DrawImage($bmp, $e.PageBounds)
        } finally {
            $bmp.Dispose()
        }
        $script:pageIndex++
        $e.HasMorePages = ($script:pageIndex -lt $pageFiles.Count)
    }
    $doc.add_PrintPage($printHandler)
    try {
        $doc.Print()
        [ordered]@{ ok = $true; printerName = $printerName; pages = $pageFiles.Count } | ConvertTo-Json -Compress
    } catch {
        [ordered]@{ ok = $false; error = $_.Exception.Message } | ConvertTo-Json -Compress
    } finally {
        $doc.Dispose()
    }
    exit 0
}
