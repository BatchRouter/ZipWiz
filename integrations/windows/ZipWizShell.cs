// Explorer may start a legacy context-menu command once for each selected item.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Reflection;
using System.Security.AccessControl;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Text;
using System.Threading;

internal static class ZipWizShell
{
    private const int Quiet = 420;
    private const int Window = 1600;
    private const int MaxPaths = 5000;
    private const int MaxPathBytes = 131072;

    private static void Main(string[] args)
    {
        if (args.Length < 2 || (args[0] != "--compress" && args[0] != "--extract"))
            return;
        string folder = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
        var paths = new List<string>();
        for (int i = 1; i < args.Length; i++)
            if (Path.IsPathRooted(args[i]))
                paths.Add(args[i]);
        if (paths.Count == 0) return;

        var user = WindowsIdentity.GetCurrent().User;
        var identity = folder.ToUpperInvariant() + args[0] + user.Value + Process.GetCurrentProcess().SessionId;
        string key;
        using (var sha = SHA256.Create())
            key = "BatchRouter.ZipWiz." + BitConverter.ToString(sha.ComputeHash(Encoding.UTF8.GetBytes(identity))).Replace("-", "");
        try
        {
            using (var leader = new Mutex(false, "Local\\" + key))
            {
                var clock = Stopwatch.StartNew();
                while (clock.ElapsedMilliseconds < Window)
                {
                    bool owns;
                    try { owns = leader.WaitOne(0); }
                    catch (AbandonedMutexException) { owns = true; }
                    if (owns)
                    {
                        try { Collect(key, user, paths); }
                        finally { leader.ReleaseMutex(); }
                        break;
                    }
                    if (Send(key, paths)) return;
                }
            }
        }
        catch (IOException) { }
        catch (UnauthorizedAccessException) { }
        Launch(folder, args[0], paths);
    }

    private static void Collect(string key, SecurityIdentifier user, List<string> paths)
    {
        var seen = new HashSet<string>(paths, StringComparer.OrdinalIgnoreCase);
        var security = new PipeSecurity();
        security.SetAccessRuleProtection(true, false);
        security.AddAccessRule(new PipeAccessRule(user, PipeAccessRights.FullControl, AccessControlType.Allow));
        var clock = Stopwatch.StartNew();
        while (paths.Count < MaxPaths && clock.ElapsedMilliseconds < Window)
        {
            using (var pipe = new NamedPipeServerStream(key, PipeDirection.InOut, 1, PipeTransmissionMode.Byte,
                PipeOptions.Asynchronous, 4096, 4096, security))
            {
                int budget = Math.Min(Quiet, Window - (int)clock.ElapsedMilliseconds);
                if (budget <= 0) return;
                var connection = pipe.BeginWaitForConnection(null, null);
                // EndWaitForConnection owns the event used by the pending I/O.
                if (!connection.AsyncWaitHandle.WaitOne(budget)) return;
                pipe.EndWaitForConnection(connection);
                try
                {
                    var countBytes = Read(pipe, 4);
                    if (countBytes == null) continue;
                    int count = BitConverter.ToInt32(countBytes, 0);
                    if (count < 1 || count > MaxPaths - paths.Count) continue;
                    var received = new List<string>();
                    for (int i = 0; i < count; i++)
                    {
                        var lengthBytes = Read(pipe, 4);
                        if (lengthBytes == null) break;
                        int length = BitConverter.ToInt32(lengthBytes, 0);
                        if (length < 1 || length > MaxPathBytes) break;
                        var bytes = Read(pipe, length);
                        if (bytes == null) break;
                        string path = new UTF8Encoding(false, true).GetString(bytes);
                        if (!Path.IsPathRooted(path)) break;
                        received.Add(path);
                    }
                    if (received.Count != count) continue;
                    // A large selection is still arriving, so wait for the rest of it.
                    clock.Restart();
                    foreach (var path in received)
                        if (seen.Add(path))
                            paths.Add(path);
                    pipe.WriteByte(1);
                    // The client closes as soon as it receives the acknowledgement.
                    // Give it a bounded chance to release the only pipe instance
                    // before the next iteration creates another listener.
                    Read(pipe, 1);
                }
                catch (IOException) { }
                catch (DecoderFallbackException) { }
            }
        }
    }

    private static byte[] Read(Stream stream, int length)
    {
        var bytes = new byte[length];
        int offset = 0;
        var clock = Stopwatch.StartNew();
        while (offset < length)
        {
            int budget = 250 - (int)clock.ElapsedMilliseconds;
            if (budget <= 0) return null;
            var read = stream.BeginRead(bytes, offset, length - offset, null, null);
            if (!read.AsyncWaitHandle.WaitOne(budget)) return null;
            int count = stream.EndRead(read);
            if (count <= 0) return null;
            offset += count;
        }
        return bytes;
    }

    private static bool Send(string key, List<string> paths)
    {
        try
        {
            using (var client = new NamedPipeClientStream(".", key, PipeDirection.InOut,
                PipeOptions.Asynchronous, TokenImpersonationLevel.Identification))
            {
                client.Connect(180);
                using (var writer = new BinaryWriter(client, Encoding.UTF8, true))
                {
                    writer.Write(paths.Count);
                    foreach (var path in paths)
                    {
                        var bytes = Encoding.UTF8.GetBytes(path);
                        writer.Write(bytes.Length);
                        writer.Write(bytes);
                    }
                    writer.Flush();
                }
                var answer = Read(client, 1);
                return answer != null && answer[0] == 1;
            }
        }
        catch (TimeoutException) { return false; }
        catch (IOException) { return false; }
    }

    private static void Launch(string folder, string action, IEnumerable<string> paths)
    {
        string desktop = Path.Combine(folder, "zipwiz-desktop.exe");
        string prefix = action + " --";
        var selection = new StringBuilder(prefix);
        foreach (var path in paths)
        {
            // Double trailing backslashes so the quote closes the Windows argument.
            string argument = "\"" + path + new string('\\', path.Length - path.TrimEnd('\\').Length) + "\"";
            if (selection.Length > prefix.Length && selection.Length + argument.Length > 30000)
            {
                Start(desktop, folder, selection.ToString());
                selection = new StringBuilder(prefix);
            }
            selection.Append(' ').Append(argument);
        }
        if (selection.Length > prefix.Length)
            Start(desktop, folder, selection.ToString());
    }

    private static void Start(string desktop, string folder, string arguments)
    {
        using (Process.Start(new ProcessStartInfo(desktop, arguments) {
            UseShellExecute = false, WorkingDirectory = folder
        })) { }
    }
}
