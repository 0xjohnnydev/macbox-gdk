// Write a rectangle through slice zero of a one-layer depth twin.
cbuffer U : register(b0) { uint4 ud; };
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    RWTexture2DArray<uint> twin = ResourceDescriptorHeap[ud.x];
    if (id.x < 93 && id.y < 31)
        twin[uint3(id.xy + uint2(5, 2), 0)] = 1 + id.x + 256 * id.y;
}
