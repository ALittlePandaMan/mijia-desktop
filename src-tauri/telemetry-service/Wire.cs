using System.Runtime.Serialization;
using System.Runtime.Serialization.Json;
using System.Text;

internal static class Wire
{
    private static DataContractJsonSerializer Serializer<T>() => new(typeof(T),
        new DataContractJsonSerializerSettings { UseSimpleDictionaryFormat = true, MaxItemsInObjectGraph = 128 });

    internal static byte[] Encode<T>(T value)
    {
        using var stream = new MemoryStream();
        Serializer<T>().WriteObject(stream, value);
        return stream.ToArray();
    }

    internal static T Decode<T>(string json)
    {
        using var stream = new MemoryStream(Encoding.UTF8.GetBytes(json));
        return (T)(Serializer<T>().ReadObject(stream) ?? throw new SerializationException("Missing frame."));
    }
}

[DataContract]
internal sealed class Reading
{
    [DataMember(Name = "value", IsRequired = true)]
    internal int Value { get; private set; }
    [DataMember(Name = "source", IsRequired = true)]
    internal string Source { get; private set; }

    internal Reading(int value, string source)
    {
        Value = value;
        Source = source;
    }
}
