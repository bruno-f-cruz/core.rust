using Bonsai.Harp;
using Harp.Toolkit.Verify;

if (args.Length is not (1 or 3) || (args.Length == 3 && args[1] != "--rounds"))
    throw new ArgumentException("Usage: burst <serial-port> [--rounds <count>]");
var rounds = args.Length == 3 ? int.Parse(args[2]) : 10;
if (rounds < 1) throw new ArgumentOutOfRangeException(nameof(rounds));

using var device = await VerifyConnection.OpenAsync(args[0], CancellationToken.None);
if (device.WhoAmI != 0)
    throw new InvalidOperationException($"Expected fixture identity 0, got {device.WhoAmI}");

var original = await device.ReadUInt16Async(32, CancellationToken.None);
var missing = 0;
try
{
    for (var round = 0; round < rounds; round++)
    foreach (var count in new[] { 16, 64, 256 })
    {
        missing += await Burst(0, MessageType.Read,
            Enumerable.Repeat(Read(0), count).ToArray());
        missing += await Burst(32, MessageType.Write,
            Enumerable.Range(0x5000, count)
                .Select(value => HarpMessage.FromUInt16(32, MessageType.Write, (ushort)value))
                .ToArray());
    }
}
finally
{
    var reply = await device.CommandAsync(
        HarpMessage.FromUInt16(32, MessageType.Write, original), CancellationToken.None);
    if (reply.GetPayloadUInt16() != original)
        throw new InvalidOperationException("Failed to restore scratch register");
}
if (missing != 0)
    throw new InvalidOperationException($"{missing} replies dropped");

async Task<int> Burst(int address, MessageType kind, HarpMessage[] requests)
{
    var replies = await device.WriteAndCollectAsync(requests, TimeSpan.FromMilliseconds(500),
        CancellationToken.None);
    var expected = kind == MessageType.Write
        ? requests.Select(message => message.GetPayloadUInt16()).ToHashSet()
        : null;
    var received = 0;
    foreach (var reply in replies.Where(message => message.MessageType != MessageType.Event))
    {
        if (!reply.IsValid || reply.Error || !reply.IsMatch(address, kind)
            || reply.PayloadType != PayloadType.TimestampedU16)
            throw new InvalidOperationException($"Unexpected reply: {reply}");
        var value = reply.GetPayloadUInt16();
        if (expected is null ? value != 0 : !expected.Remove(value))
            throw new InvalidOperationException($"Unexpected or duplicate value: {value}");
        received++;
    }
    var dropped = requests.Length - received;
    Console.WriteLine($"{kind} burst: sent {requests.Length}, received {received}, dropped {dropped}");
    return dropped;
}

static HarpMessage Read(int address) =>
    HarpMessage.FromPayload(address, MessageType.Read, PayloadType.U16, Array.Empty<byte>());
