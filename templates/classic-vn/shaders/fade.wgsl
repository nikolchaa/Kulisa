// Fade through a color: the old screen fades to the color, then the new one fades in.
// params.p[0]: x = progress (0..1), yzw = the color (linear RGB).
// params.p[1]: x = the share of the time that fading out takes (0: half of what is left), y = the
// share that the color stays.
fn fragment(in: VertexOut) -> vec4<f32> {
    let p = params.p[0].x;
    let color = vec4<f32>(params.p[0].yzw, 1.0);
    let stay = params.p[1].y;
    var leave = params.p[1].x;
    if leave == 0.0 {
        leave = (1.0 - stay) * 0.5;
    }
    if p < leave {
        return mix(textureSample(tex, samp, in.uv), color, p / leave);
    }
    return color * clamp((1.0 - p) / max(1.0 - leave - stay, 0.001), 0.0, 1.0);
}
