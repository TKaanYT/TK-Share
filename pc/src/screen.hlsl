// Turns the decoder's picture into screen colours. Done here instead of by the graphics driver's
// video converter, which on some cards "enhances" contrast and changes the phone's colours.
Texture2D<float> luma : register(t0);
Texture2D<float2> chroma : register(t1);
SamplerState smooth_clamp : register(s0);
cbuffer Settings : register(b0) {
    float2 footprint; // one screen pixel, in picture coordinates
    float chroma_shift;
    float taps;
    float4 red, green, blue; // dot(row, float4(y, cb, cr, 1))
};

void vs(uint id : SV_VertexID, out float4 position : SV_Position, out float2 at : TEXCOORD) {
    at = float2((id << 1) & 2, id & 2);
    position = float4(at * float2(2, -2) + float2(-1, 1), 0, 1);
}

float4 ps(float4 position : SV_Position, float2 at : TEXCOORD) : SV_Target {
    // Averages everything under a screen pixel, so small text stays readable in a small window.
    float y = 0;
    for (float i = 0; i < taps; i++)
        for (float j = 0; j < taps; j++)
            y += luma.SampleLevel(smooth_clamp, at + ((float2(i, j) + 0.5) / taps - 0.5) * footprint, 0);
    float4 c = float4(y / (taps * taps), chroma.SampleLevel(smooth_clamp, at + float2(chroma_shift, 0), 0), 1);
    return float4(dot(red, c), dot(green, c), dot(blue, c), 1);
}
