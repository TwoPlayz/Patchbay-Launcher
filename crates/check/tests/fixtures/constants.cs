// The compiler copies constants, so only the record of the build step tells which ones.
// expect: PB4011
using System.Reflection;
using RebirthCommon.Engine;

[assembly: AssemblyMetadata("Patchbay.Constant", """{"type":"RebirthCommon.Engine.Difficulty","member":"Expert","value":"2","at":["constants.cs",15,37,15,54]}""")]
[assembly: AssemblyMetadata("Patchbay.Constant", """{"type":"RebirthCommon.Engine.Difficulty","member":"Hard","value":"1","at":["constants.cs",16,35,16,50]}""")]
[assembly: AssemblyMetadata("Patchbay.Constant", """{"type":"RebirthCommon.Engine.Difficulty","member":"Gone","value":"3","at":["constants.cs",17,35,17,50]}""")]
[assembly: AssemblyMetadata("Patchbay.Constant", """{"type":"RebirthCommon.Engine.Limits","member":"Players","value":"4","at":["constants.cs",18,27,18,41]}""")]
[assembly: AssemblyMetadata("Patchbay.Constant", """{"type":"RebirthCommon.Engine.Limits","member":"Ratio","value":"0x3f000000","at":["constants.cs",19,27,19,39]}""")]
[assembly: AssemblyMetadata("Patchbay.Constant", """{"kind":"something else"}""")]

static class Constants
{
    static Difficulty Changed() => Difficulty.Expert; //~ PB2004
    static Difficulty Same() => Difficulty.Hard;
    static Difficulty Gone() => Difficulty.Gone; //~ PB2002
    static int Players() => Limits.Players; //~ PB2005
    static float Ratio() => Limits.Ratio;
}
