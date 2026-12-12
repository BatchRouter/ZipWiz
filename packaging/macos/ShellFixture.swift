import Foundation

let executable = URL(fileURLWithPath: CommandLine.arguments[0])
let receipt = executable.deletingLastPathComponent().deletingLastPathComponent()
    .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("selection.json")
let bytes = try JSONSerialization.data(withJSONObject: Array(CommandLine.arguments.dropFirst()))
try bytes.write(to: receipt, options: .atomic)
