using System;
using System.Diagnostics;
using System.IO;

internal static class ShellFixture
{
    private static void Main(string[] args)
    {
        string folder = AppDomain.CurrentDomain.BaseDirectory;
        string receipt = Path.Combine(folder, Process.GetCurrentProcess().Id + ".args");
        File.WriteAllLines(receipt + ".tmp", args);
        File.Move(receipt + ".tmp", receipt);
    }
}
