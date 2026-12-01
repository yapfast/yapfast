struct SubpixelOutput {
    @location(0) @blend_src(0) color: vec4<f32>,
    @location(0) @blend_src(1) coverage: vec4<f32>,
};

@fragment
fn fs_subpixel(in_frag: VertexOutput) -> SubpixelOutput {
    if in_frag.content_type == 0u {
        let glyph = textureSampleLevel(color_atlas_texture, atlas_sampler, in_frag.uv, 0.0);
        return SubpixelOutput(vec4<f32>(glyph.rgb * glyph.a, glyph.a), vec4<f32>(glyph.a));
    }

    let mask = textureSampleLevel(mask_atlas_texture, atlas_sampler, in_frag.uv, 0.0);
    let coverage = mask.rgb * in_frag.color.a;
    let alpha = max(coverage.r, max(coverage.g, coverage.b));
    return SubpixelOutput(vec4<f32>(in_frag.color.rgb * coverage, alpha), vec4<f32>(coverage, alpha));
}
