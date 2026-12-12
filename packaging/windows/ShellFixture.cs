using System;
using System.Diagnostics;
using System.IO;

internal static class ShellFixture
{
    private static void Main(string[] args)
    {
        string folder = AppDomain.CurrentDomain.BaseDirectory;
        File.WriteAllLines(Path.Combine(folder, Process.GetCurrentProcess().Id + ".args"), args);
    }
}
