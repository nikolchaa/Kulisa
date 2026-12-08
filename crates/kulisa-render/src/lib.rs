//! wgpu renderer: draws the passes that `kulisa_core::extract` produces from a scene.

mod atlas;
mod image;
mod shader;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use bytemuck::{Pod, Zeroable};
use kulisa_core::{
    BlendMode, DrawItem, EffectInput, Frame, Particle, ParticleBufferId, ParticleUniform, Pass, PassTarget,
    Rect, Scene, ShaderId, TexRef, TextureId, UVec2, Vec2, Vertex, Viewport,
};

pub use image::Image;

use atlas::ShelfPacker;

/// A window wgpu can draw into. It also serves as the display handle (needed by GL and
/// Wayland), so it must be cheap to clone, e.g. `Arc<winit::window::Window>`.
pub trait SurfaceTarget:
    wgpu::DisplayAndWindowHandle + std::fmt::Debug + Clone + Send + Sync + 'static
{
}
impl<T: wgpu::DisplayAndWindowHandle + std::fmt::Debug + Clone + Send + Sync + 'static> SurfaceTarget for T {}

/// Counters for the last rendered frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub passes: u32,
    pub draw_calls: u32,
    pub vertices: u32,
}

/// What kind of GPU the renderer runs on, for quality tiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuKind {
    Discrete,
    Integrated,
    /// A software rasterizer (CI, machines without a GPU driver).
    Software,
    /// Unknown: browsers (WebGPU, WebGL) and some mobile drivers.
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GpuInfo {
    pub name: String,
    /// `vulkan`, `metal`, `dx12`, `gl` (also WebGL2) or `browserwebgpu`.
    pub backend: String,
    pub kind: GpuKind,
}

/// Format of all render targets, transients and scratch textures.
const RT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// Images up to this size (each side) are packed into atlas pages.
const ATLAS_MAX: u32 = 512;
const SPRITE_SHADER: u32 = 0;
const PRESENT_SHADER: u32 = 1;
const GLOBALS_SIZE: u64 = size_of::<Globals>() as u64;
const PARAMS_SIZE: u64 = 64;
/// A particle draw's uniform block: the material's params, then the system's [`ParticleUniform`].
const PARTICLE_PARAMS_SIZE: u64 = PARAMS_SIZE + size_of::<ParticleUniform>() as u64;
/// The particle pipeline key used for the built-in look (no material).
const PARTICLE_DEFAULT: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    proj: [[f32; 4]; 4],
    resolution: [f32; 2],
    time: f32,
    _pad: f32,
}

impl Globals {
    fn new(size: UVec2, time: f32) -> Self {
        let (w, h) = (size.x.max(1) as f32, size.y.max(1) as f32);
        Self {
            proj: [
                [2.0 / w, 0.0, 0.0, 0.0],
                [0.0, -2.0 / h, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [-1.0, 1.0, 0.0, 1.0],
            ],
            resolution: [w, h],
            time,
            _pad: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Blend {
    Mode(BlendMode),
    /// No blending: effects and present overwrite their output.
    Replace,
}

struct GpuTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    size: UVec2,
}

enum Tex {
    Atlas {
        page: usize,
        uv: Rect,
        size: UVec2,
    },
    Own(GpuTexture),
    /// Released with [`Renderer::free_texture`]; draws as white.
    Freed,
}

struct Page {
    tex: GpuTexture,
    packer: ShelfPacker,
}

enum Output {
    /// `surface` is `None` while suspended (Android destroys the window on suspend).
    Surface {
        surface: Option<wgpu::Surface<'static>>,
        config: wgpu::SurfaceConfiguration,
    },
    Headless(GpuTexture),
}

/// Per-frame uniform slots: one globals block per pass (plus present), one params block
/// per material or effect use. Slot 0 of params is all zeros.
#[derive(Default)]
struct Uniforms {
    globals: Vec<u8>,
    params: Vec<u8>,
    item_params: Vec<Vec<u32>>,
    effect_params: Vec<Vec<u32>>,
    /// Globals slot (byte offset) per pass and effect: `resolution` is the effect's output size.
    effect_globals: Vec<Vec<u32>>,
    /// Particle uniform blocks, and each particle item's byte offset in them.
    particles: Vec<u8>,
    item_particles: Vec<Vec<u32>>,
    /// The present pass's params slot.
    present_param: u32,
}

/// Where a pass's effect chain reads and writes: indices into `Renderer::scratch`.
struct EffectPlan {
    /// What the pass's items are drawn into.
    source: usize,
    /// Each effect's output texture (`None` for the last, which writes the pass target).
    outputs: Vec<Option<usize>>,
}

/// Whether drawing `frame` depends on the clock: shaders (materials, effects, particles) get
/// `time`, so their frames change even when nothing else does.
fn reads_time(frame: &Frame) -> bool {
    frame.passes.iter().any(|p| {
        !p.effects.is_empty() || p.items.iter().any(|i| i.material.is_some() || i.particles.is_some())
    })
}

/// The output size of effect `k` of `pass`.
fn effect_size(pass: &Pass, k: usize) -> UVec2 {
    if k + 1 == pass.effects.len() {
        return pass.size;
    }
    let s = pass.effects[k].scale.clamp(0.0, 1.0);
    (pass.size.as_vec2() * s).round().as_uvec2().max(UVec2::ONE)
}

/// The image (0 = source, k + 1 = output of effect k) that `input` of effect `k` names.
fn effect_image(input: EffectInput, k: usize) -> usize {
    match input {
        EffectInput::Previous => k,
        EffectInput::Source => 0,
        EffectInput::Output(j) if (j as usize) < k => j as usize + 1,
        EffectInput::Output(_) => k,
    }
}

/// Draws scenes with wgpu. One per window (or one headless instance for tests/thumbnails).
pub struct Renderer {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    output: Output,
    /// Format of the view we draw into on the output (sRGB when the platform allows).
    out_format: wgpu::TextureFormat,
    /// The output cannot be viewed as sRGB: the screen is drawn into `screen` and encoded
    /// by a final present pass.
    encode_on_present: bool,
    screen: Option<GpuTexture>,
    size: UVec2,
    sampler: wgpu::Sampler,
    globals_layout: wgpu::BindGroupLayout,
    params_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    shaders: Vec<wgpu::ShaderModule>,
    /// User shader sources by shader index (built-ins have none), for their particle variants.
    sources: Vec<Option<(String, String)>>,
    particles: Particles,
    pipelines: HashMap<(u32, Blend, wgpu::TextureFormat), wgpu::RenderPipeline>,
    textures: Vec<Tex>,
    /// Unpacked copies of atlas images used as masks or by shaded sprites and meshes (they
    /// sample their own 0..1 UVs).
    own_copies: HashMap<TextureId, GpuTexture>,
    /// 1x1 white: the mask when a material has none.
    white_tex: GpuTexture,
    pages: Vec<Page>,
    page_size: u32,
    white_uv: Rect,
    transients: Vec<GpuTexture>,
    scratch: Vec<GpuTexture>,
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    ubuf: wgpu::Buffer,
    pbuf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    params_bg: wgpu::BindGroup,
    align: u64,
    frame: Frame,
    stats: FrameStats,
    warned_feedback: bool,
    /// Fraction of the window's pixels each side is drawn at (quality tiers), 0.25 to 1.
    render_scale: f32,
    /// This frame draws window passes into `screen`, which present then copies to the window.
    via_screen: bool,
    gpu: GpuInfo,
    /// Counts changes outside the frame that can change what it shows (textures written, the
    /// size, shaders), for [`Renderer::render`] to skip frames that would look the same.
    revision: u64,
    /// The signature of the frame on the window now, if it was presented.
    presented: Option<u64>,
    /// The last `render` found nothing changed and presented nothing.
    skipped: bool,
}

/// Particle drawing: its pipeline layout and uniform buffer, shader variants and buffers.
struct Particles {
    params_layout: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    ubuf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    align: u64,
    default: wgpu::ShaderModule,
    /// Particle variants of user shaders (None: it failed to compile; the default is used).
    modules: HashMap<u32, Option<wgpu::ShaderModule>>,
    pipelines: HashMap<(u32, Blend, wgpu::TextureFormat), wgpu::RenderPipeline>,
    buffers: Vec<Option<wgpu::Buffer>>,
}

/// Backends to try, in order. Vulkan is preferred wherever it exists.
fn backend_preference() -> Vec<wgpu::Backends> {
    use wgpu::Backends as B;
    if cfg!(target_arch = "wasm32") {
        vec![B::BROWSER_WEBGPU | B::GL]
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        vec![B::METAL]
    } else if cfg!(windows) {
        vec![B::VULKAN, B::DX12, B::GL]
    } else {
        vec![B::VULKAN, B::GL]
    }
}

fn instance_descriptor(
    backends: wgpu::Backends,
    mut desc: wgpu::InstanceDescriptor,
) -> wgpu::InstanceDescriptor {
    // WGPU_BACKEND in the environment overrides our preference.
    if std::env::var_os("WGPU_BACKEND").is_none() {
        desc.backends = backends;
    }
    // Some Android Vulkan drivers (including the emulator's) crash on debug object names.
    if cfg!(target_os = "android") {
        desc.flags.remove(wgpu::InstanceFlags::DEBUG | wgpu::InstanceFlags::VALIDATION);
    }
    desc
}

async fn create_instance(desc: wgpu::InstanceDescriptor) -> wgpu::Instance {
    #[cfg(target_arch = "wasm32")]
    {
        // Falls back to WebGL2 when `navigator.gpu` is missing or unusable.
        wgpu::util::new_instance_with_webgpu_detection(desc).await
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        wgpu::Instance::new(desc)
    }
}

/// Drivers known to crash on valid usage; the next backend in the preference list is used.
fn is_denylisted(info: &wgpu::AdapterInfo) -> bool {
    // The Android emulator's gfxstream Vulkan driver crashes in vkQueueSubmit.
    info.backend == wgpu::Backend::Vulkan && info.name.contains("GFXStream")
}

fn blend_state(blend: Blend) -> Option<wgpu::BlendState> {
    use wgpu::{BlendComponent as C, BlendFactor as F, BlendOperation::Add as Op};
    let c = |src, dst| C { src_factor: src, dst_factor: dst, operation: Op };
    let over = c(F::One, F::OneMinusSrcAlpha);
    match blend {
        Blend::Replace => None,
        Blend::Mode(BlendMode::Alpha) => Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        Blend::Mode(BlendMode::Add) => Some(wgpu::BlendState { color: c(F::One, F::One), alpha: over }),
        Blend::Mode(BlendMode::Multiply) => {
            Some(wgpu::BlendState { color: c(F::Dst, F::OneMinusSrcAlpha), alpha: over })
        }
        Blend::Mode(BlendMode::Screen) => {
            Some(wgpu::BlendState { color: c(F::One, F::OneMinusSrc), alpha: over })
        }
    }
}

fn create_gpu_texture(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    size: UVec2,
    render_target: bool,
) -> GpuTexture {
    let mut usage =
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC;
    if render_target {
        usage |= wgpu::TextureUsages::RENDER_ATTACHMENT;
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: RT_FORMAT,
        usage,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    });
    GpuTexture { texture, view, bind_group, size }
}

fn uniform_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buf: &wgpu::Buffer,
    size: u64,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: buf,
                offset: 0,
                size: wgpu::BufferSize::new(size),
            }),
        }],
    })
}

/// Grows `buf` to hold `needed` bytes; returns true if it was recreated.
fn ensure_capacity(device: &wgpu::Device, buf: &mut wgpu::Buffer, needed: u64) -> bool {
    if needed <= buf.size() {
        return false;
    }
    *buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: needed.next_power_of_two().max(256),
        usage: buf.usage(),
        mapped_at_creation: false,
    });
    true
}

fn ortho_quad(size: UVec2, frame: &mut Frame) -> std::ops::Range<u32> {
    let (w, h) = (size.x as f32, size.y as f32);
    let v0 = frame.vertices.len() as u32;
    let i0 = frame.indices.len() as u32;
    for (pos, uv) in
        [([0.0, 0.0], [0.0, 0.0]), ([w, 0.0], [1.0, 0.0]), ([w, h], [1.0, 1.0]), ([0.0, h], [0.0, 1.0])]
    {
        frame.vertices.push(Vertex { pos, uv, color: [255; 4], data: [0; 4] });
    }
    frame.indices.extend([0, 1, 2, 0, 2, 3].map(|i| v0 + i));
    i0..i0 + 6
}

impl Renderer {
    /// Creates a renderer drawing into `target`. `size` is the drawable size in pixels.
    pub async fn new(target: impl SurfaceTarget, size: (u32, u32)) -> Result<Self, String> {
        for backends in backend_preference() {
            let desc = wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(target.clone()));
            let instance = create_instance(instance_descriptor(backends, desc)).await;
            let surface = match instance.create_surface(target.clone()) {
                Ok(s) => s,
                Err(e) => {
                    log::warn!("no surface for {backends:?}: {e}");
                    continue;
                }
            };
            let options = wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            };
            match instance.request_adapter(&options).await {
                Ok(a) if is_denylisted(&a.get_info()) => {
                    log::warn!("skipping unreliable driver: {}", a.get_info().name)
                }
                Ok(adapter) => {
                    return Self::init(instance, adapter, Some(surface), UVec2::new(size.0, size.1)).await;
                }
                Err(e) => log::warn!("no adapter for {backends:?}: {e}"),
            }
        }
        Err("no usable GPU adapter".into())
    }

    /// Creates a renderer that draws into an offscreen texture (tests, thumbnails). Falls back
    /// to a software adapter when no GPU is available.
    pub async fn headless(width: u32, height: u32) -> Result<Self, String> {
        for force_fallback_adapter in [false, true] {
            for backends in backend_preference() {
                let desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
                let instance = create_instance(instance_descriptor(backends, desc)).await;
                let options = wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: None,
                    force_fallback_adapter,
                    apply_limit_buckets: false,
                };
                if let Ok(adapter) = instance.request_adapter(&options).await
                    && !is_denylisted(&adapter.get_info())
                {
                    return Self::init(instance, adapter, None, UVec2::new(width, height)).await;
                }
            }
        }
        Err("no usable GPU adapter".into())
    }

    async fn init(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        surface: Option<wgpu::Surface<'static>>,
        size: UVec2,
    ) -> Result<Self, String> {
        let info = adapter.get_info();
        log::info!("GPU: {} ({:?}, {:?})", info.name, info.backend, info.device_type);
        let limits = adapter.limits();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("kulisa"),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(limits.clone()),
                ..Default::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        let size = size.max(UVec2::ONE);
        // Uniform slots must be a multiple of the *device's* (requested) alignment.
        let device_align = device.limits().min_uniform_buffer_offset_alignment as u64;
        let align = GLOBALS_SIZE.max(PARAMS_SIZE).div_ceil(device_align) * device_align;

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform_layout = |label, size| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(size),
                    },
                    count: None,
                }],
            })
        };
        let globals_layout = uniform_layout("globals", GLOBALS_SIZE);
        let params_layout = uniform_layout("params", PARAMS_SIZE);
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kulisa"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&texture_layout),
                Some(&params_layout),
                Some(&texture_layout),
            ],
            ..Default::default()
        });

        let particle_params_layout = uniform_layout("particle params", PARTICLE_PARAMS_SIZE);
        let particle_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kulisa particles"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&texture_layout),
                Some(&particle_params_layout),
                Some(&texture_layout),
            ],
            ..Default::default()
        });

        let (output, out_format, encode_on_present) = match surface {
            Some(surface) => {
                let caps = surface.get_capabilities(&adapter);
                let surface_format =
                    caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
                let view_formats_ok = adapter
                    .get_downlevel_capabilities()
                    .flags
                    .contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS);
                let (out_format, encode) = if surface_format.is_srgb() {
                    (surface_format, false)
                } else if view_formats_ok {
                    (surface_format.add_srgb_suffix(), false)
                } else {
                    (surface_format, true)
                };
                let alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
                    wgpu::CompositeAlphaMode::Opaque
                } else {
                    caps.alpha_modes[0]
                };
                let config = wgpu::SurfaceConfiguration {
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    format: surface_format,
                    width: size.x,
                    height: size.y,
                    present_mode: wgpu::PresentMode::AutoVsync,
                    desired_maximum_frame_latency: 2,
                    alpha_mode,
                    view_formats: if out_format != surface_format { vec![out_format] } else { vec![] },
                    color_space: wgpu::SurfaceColorSpace::Auto,
                };
                surface.configure(&device, &config);
                (Output::Surface { surface: Some(surface), config }, out_format, encode)
            }
            None => (
                Output::Headless(create_gpu_texture(&device, &texture_layout, &sampler, size, true)),
                RT_FORMAT,
                false,
            ),
        };

        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let ubuf = buffer("globals", 16 * align, wgpu::BufferUsages::UNIFORM);
        let pbuf = buffer("params", 64 * align, wgpu::BufferUsages::UNIFORM);
        let globals_bg = uniform_bind_group(&device, &globals_layout, &ubuf, GLOBALS_SIZE);
        let params_bg = uniform_bind_group(&device, &params_layout, &pbuf, PARAMS_SIZE);
        let vbuf = buffer("vertices", 1 << 16, wgpu::BufferUsages::VERTEX);
        let particle_align = PARTICLE_PARAMS_SIZE.div_ceil(device_align) * device_align;
        let particle_ubuf = buffer("particle params", 16 * particle_align, wgpu::BufferUsages::UNIFORM);
        let particle_bg =
            uniform_bind_group(&device, &particle_params_layout, &particle_ubuf, PARTICLE_PARAMS_SIZE);
        let particle_default = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("particles"),
            source: wgpu::ShaderSource::Wgsl(Cow::Owned(shader::build_particles(
                "particles",
                shader::PARTICLE,
            )?)),
        });
        let white_tex = create_gpu_texture(&device, &texture_layout, &sampler, UVec2::ONE, false);
        let ibuf = buffer("indices", 1 << 16, wgpu::BufferUsages::INDEX);

        let mut r = Self {
            instance,
            adapter,
            device,
            queue,
            output,
            out_format,
            encode_on_present,
            screen: None,
            size,
            sampler,
            globals_layout,
            params_layout,
            texture_layout,
            pipeline_layout,
            shaders: Vec::new(),
            sources: Vec::new(),
            particles: Particles {
                params_layout: particle_params_layout,
                layout: particle_layout,
                ubuf: particle_ubuf,
                bind_group: particle_bg,
                align: particle_align,
                default: particle_default,
                modules: HashMap::new(),
                pipelines: HashMap::new(),
                buffers: Vec::new(),
            },
            pipelines: HashMap::new(),
            textures: Vec::new(),
            own_copies: HashMap::new(),
            white_tex,
            pages: Vec::new(),
            page_size: limits.max_texture_dimension_2d.min(2048),
            white_uv: Rect::UNIT,
            transients: Vec::new(),
            scratch: Vec::new(),
            vbuf,
            ibuf,
            ubuf,
            pbuf,
            globals_bg,
            params_bg,
            align,
            frame: Frame::default(),
            stats: FrameStats::default(),
            warned_feedback: false,
            render_scale: 1.0,
            revision: 0,
            presented: None,
            skipped: false,
            via_screen: false,
            gpu: GpuInfo {
                name: info.name.clone(),
                backend: format!("{:?}", info.backend).to_lowercase(),
                kind: match info.device_type {
                    wgpu::DeviceType::DiscreteGpu => GpuKind::Discrete,
                    wgpu::DeviceType::IntegratedGpu => GpuKind::Integrated,
                    wgpu::DeviceType::Cpu => GpuKind::Software,
                    _ => GpuKind::Other,
                },
            },
        };
        r.upload(&r.white_tex.texture, 0, 0, &Image::solid(1, 1, [255; 4]));
        let sprite = r.module("sprite", shader::build("sprite", shader::SPRITE)?);
        let present = r.module("present", shader::build("present", shader::PRESENT_ENCODE)?);
        r.shaders.extend([sprite, present]);
        r.sources.extend([None, None]);
        // Page 0 holds a white texel for solid-color draws.
        r.add_page();
        let (_, uv) = r.pack(&Image::solid(1, 1, [255; 4])).expect("an empty page fits a texel");
        let center = (uv.min + uv.max) * 0.5;
        r.white_uv = Rect { min: center, max: center };
        Ok(r)
    }

    fn module(&self, label: &str, source: String) -> wgpu::ShaderModule {
        self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(Cow::Owned(source)),
        })
    }

    fn new_texture(&self, size: UVec2, render_target: bool) -> GpuTexture {
        create_gpu_texture(
            &self.device,
            &self.texture_layout,
            &self.sampler,
            size.max(UVec2::ONE),
            render_target,
        )
    }

    /// Drawable size in pixels.
    pub fn size(&self) -> UVec2 {
        self.size
    }

    /// The GPU and graphics API in use.
    pub fn gpu(&self) -> &GpuInfo {
        &self.gpu
    }

    /// Draws the window at `scale` (0.25 to 1) of its pixels on each side and stretches the
    /// result over it: fewer pixels to fill on weak GPUs. Headless renderers ignore it.
    pub fn set_render_scale(&mut self, scale: f32) {
        self.revision += 1;
        self.render_scale = scale.clamp(0.25, 1.0);
    }

    pub fn render_scale(&self) -> f32 {
        self.render_scale
    }

    /// Counters for the last rendered frame.
    /// Makes the next `render` draw and present even if nothing changed (the window was
    /// uncovered, or the system asked for a repaint).
    pub fn invalidate(&mut self) {
        self.presented = None;
    }

    /// Whether the last `render` presented nothing, because the frame would have looked like
    /// the one on screen. The window waits for its next refresh rather than drawing again.
    pub fn skipped(&self) -> bool {
        self.skipped
    }

    /// What a window frame shows, as one number: its geometry and passes, and everything
    /// outside it that changes the picture (see `revision`).
    fn signature(&self, frame: &Frame) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.revision, self.size, self.render_scale.to_bits(), frame.transients).hash(&mut h);
        bytemuck::cast_slice::<_, u8>(&frame.vertices).hash(&mut h);
        frame.indices.hash(&mut h);
        for p in &frame.passes {
            (p.target, p.size, p.items.len()).hash(&mut h);
            p.clear.map(|c| [c.r, c.g, c.b, c.a].map(f32::to_bits)).hash(&mut h);
            for i in &p.items {
                (i.texture, i.blend, i.unpack, i.clip, i.vertices.clone(), i.indices.clone()).hash(&mut h);
            }
        }
        h.finish()
    }

    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.revision += 1;
        if width == 0 || height == 0 || UVec2::new(width, height) == self.size {
            return;
        }
        self.size = UVec2::new(width, height);
        let new_headless =
            matches!(self.output, Output::Headless(_)).then(|| self.new_texture(self.size, true));
        match &mut self.output {
            Output::Surface { surface, config } => {
                config.width = width;
                config.height = height;
                if let Some(surface) = surface {
                    surface.configure(&self.device, config);
                }
            }
            Output::Headless(tex) => *tex = new_headless.unwrap(),
        }
        // Screen-sized textures (and effect scratch at fractions of it) are recreated on demand.
        self.transients.clear();
        self.screen = None;
        self.scratch.clear();
    }

    /// Drops the window surface (Android destroys the window on suspend). The device,
    /// textures and pipelines stay, so handles held by scripts remain valid.
    pub fn suspend(&mut self) {
        self.revision += 1;
        if let Output::Surface { surface, .. } = &mut self.output {
            *surface = None;
        }
    }

    /// Attaches a new window after [`Renderer::suspend`].
    pub fn resume(&mut self, target: impl SurfaceTarget, width: u32, height: u32) -> Result<(), String> {
        self.revision += 1;
        let Output::Surface { surface, config } = &mut self.output else {
            return Err("a headless renderer has no window".into());
        };
        let new = self.instance.create_surface(target).map_err(|e| e.to_string())?;
        if !self.adapter.is_surface_supported(&new) {
            return Err("the new window is not supported by this GPU adapter".into());
        }
        config.width = width.max(1);
        config.height = height.max(1);
        new.configure(&self.device, config);
        *surface = Some(new);
        self.size = UVec2::new(config.width, config.height);
        self.transients.clear();
        self.screen = None;
        Ok(())
    }

    /// Draws offscreen (tests, tools) rather than into a window.
    pub fn is_headless(&self) -> bool {
        matches!(self.output, Output::Headless(_))
    }

    pub fn is_suspended(&self) -> bool {
        matches!(self.output, Output::Surface { surface: None, .. })
    }

    /// Uploads an image. Small images share atlas pages, which keeps them batchable.
    pub fn create_texture(&mut self, image: &Image) -> TextureId {
        self.revision += 1;
        let size = UVec2::new(image.width, image.height);
        let id = TextureId(self.textures.len() as u32);
        if (1..=ATLAS_MAX).contains(&image.width) && (1..=ATLAS_MAX).contains(&image.height) {
            let packed = self.pack(image).or_else(|| {
                self.add_page();
                self.pack(image)
            });
            if let Some((page, uv)) = packed {
                self.textures.push(Tex::Atlas { page, uv, size });
                return id;
            }
        }
        let tex = self.new_texture(size, false);
        self.upload(&tex.texture, 0, 0, image);
        self.textures.push(Tex::Own(tex));
        id
    }

    /// Uploads an image into its own texture, never an atlas page, so
    /// [`Renderer::free_texture`] gives its memory back (e.g. save thumbnails).
    pub fn create_texture_unpacked(&mut self, image: &Image) -> TextureId {
        self.revision += 1;
        let tex = self.new_texture(UVec2::new(image.width, image.height), false);
        self.upload(&tex.texture, 0, 0, image);
        self.textures.push(Tex::Own(tex));
        TextureId(self.textures.len() as u32 - 1)
    }

    /// Replaces an image's pixels, keeping its id (live reload). An atlas image of the same
    /// size is overwritten in place; otherwise the image moves (old atlas space is not reused).
    pub fn replace_texture(&mut self, id: TextureId, image: &Image) {
        self.revision += 1;
        let size = UVec2::new(image.width, image.height);
        let i = id.0 as usize;
        if i >= self.textures.len() {
            return;
        }
        self.own_copies.remove(&id);
        if let Tex::Atlas { page, uv, size: old } = &self.textures[i]
            && *old == size
        {
            let (page, uv) = (*page, *uv);
            let ps = self.page_size as f32;
            // Packed images sit inside a 1px extruded border.
            let (x, y) = ((uv.min.x * ps).round() as u32 - 1, (uv.min.y * ps).round() as u32 - 1);
            self.upload(&self.pages[page].tex.texture, x, y, &image.extruded(1));
            return;
        }
        let new = self.create_texture(image);
        self.textures.swap(i, new.0 as usize);
        self.textures.pop();
    }

    /// Replaces an unpacked texture's pixels with `rgba`, every frame if need be (a video). A new
    /// size gets a new texture under the same id.
    pub fn update_texture(&mut self, id: TextureId, width: u32, height: u32, rgba: &[u8]) {
        self.revision += 1;
        self.resize_own(id, width, height);
        if let Some(Tex::Own(tex)) = self.textures.get(id.0 as usize) {
            self.upload_bytes(&tex.texture, 0, 0, width, height, rgba);
        }
    }

    /// Replaces an unpacked texture's pixels with what a `<video>` shows now.
    #[cfg(target_arch = "wasm32")]
    pub fn update_texture_from_video(
        &mut self,
        id: TextureId,
        video: &web_sys::HtmlVideoElement,
        width: u32,
        height: u32,
    ) {
        self.revision += 1;
        self.resize_own(id, width, height);
        if let Some(Tex::Own(tex)) = self.textures.get(id.0 as usize) {
            self.queue.copy_external_image_to_texture(
                &wgpu::CopyExternalImageSourceInfo {
                    source: wgpu::ExternalImageSource::HTMLVideoElement(video.clone()),
                    origin: wgpu::Origin2d::ZERO,
                    flip_y: false,
                },
                wgpu::CopyExternalImageDestInfo {
                    texture: &tex.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                    color_space: wgpu::PredefinedColorSpace::Srgb,
                    premultiplied_alpha: true,
                },
                wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            );
        }
    }

    /// Gives an unpacked texture a new size, when it needs one. Its bind group changes too.
    fn resize_own(&mut self, id: TextureId, width: u32, height: u32) {
        let size = UVec2::new(width, height);
        let i = id.0 as usize;
        if matches!(self.textures.get(i), Some(Tex::Own(t)) if t.size != size) {
            // Render attachment usage is what copying from a web video asks of a texture.
            self.textures[i] = Tex::Own(self.new_texture(size, cfg!(target_arch = "wasm32")));
            self.own_copies.remove(&id);
        }
    }

    /// Releases a texture. Unpacked textures and render targets free their memory; atlas
    /// space is not reclaimed. Sprites still showing it draw white.
    pub fn free_texture(&mut self, id: TextureId) {
        self.revision += 1;
        if let Some(t) = self.textures.get_mut(id.0 as usize) {
            *t = Tex::Freed;
        }
        self.own_copies.remove(&id);
    }

    /// Creates a render target for a [`kulisa_core::Target`] node; sprites can show it.
    pub fn create_target(&mut self, width: u32, height: u32) -> TextureId {
        self.revision += 1;
        let tex = self.new_texture(UVec2::new(width, height), true);
        self.textures.push(Tex::Own(tex));
        TextureId(self.textures.len() as u32 - 1)
    }

    /// Size of a texture in pixels.
    pub fn texture_size(&self, id: TextureId) -> Option<UVec2> {
        match self.textures.get(id.0 as usize)? {
            Tex::Atlas { size, .. } => Some(*size),
            Tex::Own(t) => Some(t.size),
            Tex::Freed => None,
        }
    }

    /// Compiles a user shader. `name` (e.g. its file path) prefixes error messages.
    pub fn create_shader(&mut self, name: &str, source: &str) -> Result<ShaderId, String> {
        self.revision += 1;
        let full = shader::build(name, source)?;
        self.shaders.push(self.module(name, full));
        self.sources.push(Some((name.to_string(), source.to_string())));
        Ok(ShaderId(self.shaders.len() as u32 - 1))
    }

    /// Replaces a user shader's source (live reload). On error the old shader stays.
    pub fn reload_shader(&mut self, id: ShaderId, name: &str, source: &str) -> Result<(), String> {
        self.revision += 1;
        if id.0 <= PRESENT_SHADER || id.0 as usize >= self.shaders.len() {
            return Err(format!("{name}: not a user shader"));
        }
        let full = shader::build(name, source)?;
        self.shaders[id.0 as usize] = self.module(name, full);
        self.sources[id.0 as usize] = Some((name.to_string(), source.to_string()));
        self.pipelines.retain(|(s, _, _), _| *s != id.0);
        self.particles.modules.remove(&id.0);
        self.particles.pipelines.retain(|(s, _, _), _| *s != id.0);
        Ok(())
    }

    /// Makes a GPU buffer for a particle system's `capacity` records.
    pub fn create_particles(&mut self, capacity: u32) -> ParticleBufferId {
        self.revision += 1;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("particles"),
            size: (capacity.max(1) as u64) * size_of::<Particle>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.particles.buffers.push(Some(buffer));
        ParticleBufferId(self.particles.buffers.len() as u32 - 1)
    }

    /// Uploads particle records starting at record `first`.
    pub fn write_particles(&mut self, id: ParticleBufferId, first: usize, records: &[Particle]) {
        self.revision += 1;
        if let Some(Some(buf)) = self.particles.buffers.get(id.0 as usize) {
            let at = (first * size_of::<Particle>()) as u64;
            let bytes: &[u8] = bytemuck::cast_slice(records);
            if at + bytes.len() as u64 <= buf.size() {
                self.queue.write_buffer(buf, at, bytes);
            }
        }
    }

    /// Releases a particle buffer (its system was removed).
    pub fn free_particles(&mut self, id: ParticleBufferId) {
        self.revision += 1;
        if let Some(b) = self.particles.buffers.get_mut(id.0 as usize) {
            *b = None;
        }
    }

    /// The particle shader key for an item (a user shader index, or the default look), making
    /// the user shader's particle variant on first use.
    fn particle_key(&mut self, item: &DrawItem) -> u32 {
        let Some(m) = item.material else { return PARTICLE_DEFAULT };
        let i = self.shader_index(m.shader);
        if !self.particles.modules.contains_key(&i) {
            let module = match self.sources.get(i as usize).cloned().flatten() {
                Some((name, src)) => match shader::build_particles(&name, &src) {
                    Ok(full) => Some(self.module(&name, full)),
                    Err(e) => {
                        log::warn!("{e}");
                        None
                    }
                },
                None => None,
            };
            self.particles.modules.insert(i, module);
        }
        if self.particles.modules[&i].is_some() { i } else { PARTICLE_DEFAULT }
    }

    fn particle_pipeline(&mut self, key: u32, blend: Blend, format: wgpu::TextureFormat) {
        if self.particles.pipelines.contains_key(&(key, blend, format)) {
            return;
        }
        let module = match key {
            PARTICLE_DEFAULT => &self.particles.default,
            k => self.particles.modules[&k].as_ref().unwrap_or(&self.particles.default),
        };
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("particles"),
            layout: Some(&self.particles.layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Particle>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x4, 1 => Float32x4, 2 => Float32x2, 3 => Unorm8x4
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: blend_state(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        self.particles.pipelines.insert((key, blend, format), pipeline);
    }

    fn add_page(&mut self) {
        let tex = self.new_texture(UVec2::splat(self.page_size), false);
        self.pages.push(Page { tex, packer: ShelfPacker::new(self.page_size) });
    }

    /// Packs `image` (with a 1px extruded border) into the newest page that fits.
    fn pack(&mut self, image: &Image) -> Option<(usize, Rect)> {
        let padded = image.extruded(1);
        let index = self.pages.len().checked_sub(1)?;
        let (x, y) = self.pages[index].packer.alloc(padded.width, padded.height)?;
        self.upload(&self.pages[index].tex.texture, x, y, &padded);
        let s = self.page_size as f32;
        let min = Vec2::new((x + 1) as f32, (y + 1) as f32) / s;
        let max = min + Vec2::new(image.width as f32, image.height as f32) / s;
        Some((index, Rect { min, max }))
    }

    fn upload(&self, texture: &wgpu::Texture, x: u32, y: u32, image: &Image) {
        self.upload_bytes(texture, x, y, image.width, image.height, &image.pixels);
    }

    fn upload_bytes(&self, texture: &wgpu::Texture, x: u32, y: u32, width: u32, height: u32, pixels: &[u8]) {
        if width == 0 || height == 0 {
            return;
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
    }

    fn pipeline(&mut self, shader: u32, blend: Blend, format: wgpu::TextureFormat) {
        let key = (shader, blend, format);
        if self.pipelines.contains_key(&key) {
            return;
        }
        let module = &self.shaders[shader as usize];
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4, 3 => Float16x4
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: blend_state(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.insert(key, pipeline);
    }

    fn shader_index(&self, id: ShaderId) -> u32 {
        if (id.0 as usize) < self.shaders.len() { id.0 } else { SPRITE_SHADER }
    }

    /// Format of the texture a pass writes into. Captures always write `RT_FORMAT`.
    fn target_format(&self, target: PassTarget, capture: bool) -> wgpu::TextureFormat {
        match target {
            PassTarget::Surface if !self.via_screen && !capture => self.out_format,
            _ => RT_FORMAT,
        }
    }

    /// Remaps sprite UVs into atlas pages and the white texel.
    fn remap_uvs(&self, frame: &mut Frame) {
        for pass in &frame.passes {
            for item in &pass.items {
                let uv = match item.texture {
                    // Unpacked items sample their own copy: UVs stay 0..1 over the image.
                    TexRef::Texture(_) | TexRef::White if item.unpack => continue,
                    TexRef::Texture(id) => match self.textures.get(id.0 as usize) {
                        Some(Tex::Atlas { uv, .. }) => *uv,
                        Some(Tex::Own(_)) => continue,
                        Some(Tex::Freed) | None => self.white_uv,
                    },
                    TexRef::White => self.white_uv,
                    TexRef::Transient(_) => continue,
                };
                for v in &mut frame.vertices[item.vertices.start as usize..item.vertices.end as usize] {
                    v.uv = (uv.min + uv.size() * Vec2::from(v.uv)).to_array();
                }
            }
        }
    }

    /// `layout` is the size the frame was laid out for: window passes keep its coordinates
    /// (and `in.pixel`, `resolution`) even when a render scale draws them smaller.
    fn uniforms(&self, frame: &Frame, time: f32, layout: UVec2) -> Uniforms {
        let a = self.align as usize;
        let mut u = Uniforms::default();
        let push_globals = |u: &mut Uniforms, size: UVec2| {
            let at = u.globals.len();
            u.globals.resize(at + a, 0);
            u.globals[at..at + GLOBALS_SIZE as usize]
                .copy_from_slice(bytemuck::bytes_of(&Globals::new(size, time)));
            at as u32
        };
        for pass in &frame.passes {
            let windowed = matches!(pass.target, PassTarget::Surface | PassTarget::Transient(_));
            push_globals(&mut u, if windowed { layout } else { pass.size });
        }
        // Present pass globals, then one slot per effect.
        push_globals(&mut u, self.size);
        for pass in &frame.passes {
            let slots = (0..pass.effects.len()).map(|k| push_globals(&mut u, effect_size(pass, k))).collect();
            u.effect_globals.push(slots);
        }

        u.params.resize(a, 0); // slot 0: zeros
        let mut push = |params: &[f32; 16]| {
            let at = u.params.len();
            u.params.resize(at + a, 0);
            u.params[at..at + PARAMS_SIZE as usize].copy_from_slice(bytemuck::cast_slice(params));
            (at / a) as u32
        };
        let pa = self.particles.align as usize;
        for pass in &frame.passes {
            let offsets = pass
                .items
                .iter()
                .map(|i| match &i.particles {
                    Some(pd) => {
                        let at = u.particles.len();
                        u.particles.resize(at + pa, 0);
                        let params = i.material.map_or([0.0; 16], |m| m.params);
                        u.particles[at..at + PARAMS_SIZE as usize]
                            .copy_from_slice(bytemuck::cast_slice(&params));
                        u.particles[at + PARAMS_SIZE as usize..at + PARTICLE_PARAMS_SIZE as usize]
                            .copy_from_slice(bytemuck::bytes_of(&pd.uniform));
                        at as u32
                    }
                    None => 0,
                })
                .collect();
            u.item_particles.push(offsets);
        }
        for pass in &frame.passes {
            u.item_params
                .push(pass.items.iter().map(|i| i.material.map_or(0, |m| push(&m.params))).collect());
            u.effect_params.push(pass.effects.iter().map(|e| push(&e.material.params)).collect());
        }
        // Present encodes to sRGB itself only where the window has no sRGB view.
        let mut encode = [0.0; 16];
        encode[0] = if self.encode_on_present { 1.0 } else { 0.0 };
        u.present_param = push(&encode);
        u
    }

    /// A scratch texture of `size` not in `busy`, made if needed; it is added to `busy`.
    fn take_scratch(&mut self, size: UVec2, busy: &mut Vec<usize>) -> usize {
        let found = (0..self.scratch.len()).find(|i| self.scratch[*i].size == size && !busy.contains(i));
        let i = found.unwrap_or_else(|| {
            self.scratch.push(self.new_texture(size, true));
            self.scratch.len() - 1
        });
        busy.push(i);
        i
    }

    /// Picks scratch textures for a pass's effect chain: the source, then each effect's output
    /// at its size. An image goes back to the pool after the last effect that reads it, so a
    /// plain chain ping-pongs between two textures.
    fn plan_effects(&mut self, pass: &Pass) -> EffectPlan {
        let n = pass.effects.len();
        // The last effect that reads each image (0 = source, k + 1 = effect k's output).
        let mut last_use = vec![0usize; n + 1];
        for (k, e) in pass.effects.iter().enumerate() {
            for input in std::iter::once(e.input).chain(e.mask_input) {
                let img = effect_image(input, k);
                last_use[img] = last_use[img].max(k);
            }
        }
        let mut busy = Vec::new();
        let source = self.take_scratch(pass.size, &mut busy);
        let mut images = vec![source];
        let mut outputs = Vec::with_capacity(n);
        let mut freed = vec![false; n + 1];
        for k in 0..n {
            // Images that no effect from k on reads go back to the pool (once: their texture
            // may hold a later image by then).
            for (img, tex) in images.iter().enumerate() {
                if last_use[img] < k && !freed[img] {
                    freed[img] = true;
                    busy.retain(|b| b != tex);
                }
            }
            if k + 1 == n {
                outputs.push(None);
            } else {
                let t = self.take_scratch(effect_size(pass, k), &mut busy);
                images.push(t);
                outputs.push(Some(t));
            }
        }
        EffectPlan { source, outputs }
    }

    fn texture_bind_group(&self, item: &DrawItem) -> &wgpu::BindGroup {
        match item.texture {
            TexRef::Texture(id) => match self.textures.get(id.0 as usize) {
                // Unpacked items use a copy of the atlas image (made by `prepare_copies`).
                Some(Tex::Atlas { .. }) if item.unpack => {
                    self.own_copies.get(&id).map_or(&self.white_tex.bind_group, |t| &t.bind_group)
                }
                Some(Tex::Atlas { page, .. }) => &self.pages[*page].tex.bind_group,
                Some(Tex::Own(t)) => &t.bind_group,
                Some(Tex::Freed) | None if item.unpack => &self.white_tex.bind_group,
                Some(Tex::Freed) | None => &self.pages[0].tex.bind_group,
            },
            TexRef::White if item.unpack => &self.white_tex.bind_group,
            TexRef::White => &self.pages[0].tex.bind_group,
            TexRef::Transient(k) => &self.transients[k as usize].bind_group,
        }
    }

    fn mask_bind_group(&self, mask: Option<TextureId>) -> &wgpu::BindGroup {
        let Some(id) = mask else { return &self.white_tex.bind_group };
        match self.textures.get(id.0 as usize) {
            Some(Tex::Own(t)) => &t.bind_group,
            Some(Tex::Atlas { .. }) => {
                self.own_copies.get(&id).map_or(&self.white_tex.bind_group, |t| &t.bind_group)
            }
            _ => &self.white_tex.bind_group,
        }
    }

    /// Copies atlas images used as masks, or drawn by sprites and meshes with a shader, into
    /// their own textures (once), so those shaders see 0..1 UVs over the image.
    fn prepare_copies(&mut self, frame: &Frame, encoder: &mut wgpu::CommandEncoder) {
        let wanted = frame.passes.iter().flat_map(|p| {
            p.items
                .iter()
                .filter_map(|i| i.material.and_then(|m| m.mask))
                .chain(p.items.iter().filter_map(|i| match i.texture {
                    TexRef::Texture(id) if i.unpack => Some(id),
                    _ => None,
                }))
                .chain(p.effects.iter().filter_map(|e| e.material.mask))
        });
        let mut missing: Vec<TextureId> = Vec::new();
        for id in wanted {
            if matches!(self.textures.get(id.0 as usize), Some(Tex::Atlas { .. }))
                && !self.own_copies.contains_key(&id)
                && !missing.contains(&id)
            {
                missing.push(id);
            }
        }
        for id in missing {
            let Some(Tex::Atlas { page, uv, size }) = self.textures.get(id.0 as usize) else { continue };
            let (page, size) = (*page, *size);
            let origin = (uv.min * self.page_size as f32).round();
            let copy = self.new_texture(size, false);
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.pages[page].tex.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: origin.x as u32, y: origin.y as u32, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &copy.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 },
            );
            self.own_copies.insert(id, copy);
        }
    }

    /// Renders `scene` laid out by `viewport` and presents it. `time` is in seconds.
    pub fn render(&mut self, scene: &Scene, viewport: &Viewport, time: f32) {
        self.draw_scene(scene, viewport, time, None, None);
    }

    /// Like [`Renderer::render`], then draws `overlay` on top in window pixels (no camera,
    /// letterbox or screen effects): engine views such as the error view.
    pub fn render_with_overlay(&mut self, scene: &Scene, viewport: &Viewport, overlay: &Scene, time: f32) {
        self.draw_scene(scene, viewport, time, None, Some(overlay));
    }

    /// Renders `scene` into the render target `target` as if the target were the window
    /// (screen transitions, save thumbnails). Nothing is presented.
    pub fn capture(
        &mut self,
        scene: &Scene,
        viewport: &Viewport,
        time: f32,
        target: TextureId,
    ) -> Result<(), String> {
        self.revision += 1;
        let size = match self.textures.get(target.0 as usize) {
            Some(Tex::Own(t)) if t.texture.usage().contains(wgpu::TextureUsages::RENDER_ATTACHMENT) => t.size,
            _ => return Err(format!("texture {} is not a render target", target.0)),
        };
        self.draw_scene(scene, viewport, time, Some((target, size)), None);
        Ok(())
    }

    fn draw_scene(
        &mut self,
        scene: &Scene,
        viewport: &Viewport,
        time: f32,
        capture: Option<(TextureId, UVec2)>,
        overlay: Option<&Scene>,
    ) {
        let size = capture.map_or(self.size, |(_, s)| s);
        let capturing = capture.is_some();
        let mut frame = std::mem::take(&mut self.frame);
        kulisa_core::extract(scene, &viewport.layout(size), size, &mut frame);
        if let Some(overlay) = overlay {
            kulisa_core::extract_overlay(overlay, size, &mut frame);
        }
        self.remap_uvs(&mut frame);

        // Render scale: window passes draw into a smaller screen texture that present
        // stretches over the window. Geometry stays in window pixels (the projection maps it).
        let windowed = !capturing && matches!(self.output, Output::Surface { .. });
        let scale = if windowed { self.render_scale } else { 1.0 };
        let draw = (size.as_vec2() * scale).round().as_uvec2().max(UVec2::ONE);
        self.via_screen = windowed && (self.encode_on_present || draw != size);
        if draw != size {
            for pass in &mut frame.passes {
                if matches!(pass.target, PassTarget::Surface | PassTarget::Transient(_)) {
                    pass.size = draw;
                    for item in &mut pass.items {
                        if let Some([x, y, w, h]) = item.clip {
                            let s = |v: u32| (v as f32 * scale).round() as u32;
                            item.clip = Some([s(x), s(y), s(w).max(1), s(h).max(1)]);
                        }
                    }
                }
            }
        }

        // A window frame that would look like the one on screen is not drawn again: nothing
        // moved, no texture or size changed, and no shader reads the clock. Idle games then
        // cost no GPU time.
        let signature = (windowed && !reads_time(&frame)).then(|| self.signature(&frame));
        self.skipped = signature.is_some() && signature == self.presented;
        if self.skipped {
            self.frame = frame;
            return;
        }
        if windowed {
            self.presented = None;
        }

        // A full-target quad for every effect (at its output size), plus one for present.
        let effect_quads: Vec<Vec<_>> = frame
            .passes
            .clone()
            .iter()
            .map(|p| (0..p.effects.len()).map(|k| ortho_quad(effect_size(p, k), &mut frame)).collect())
            .collect();
        let present_quad = ortho_quad(self.size, &mut frame);
        let uniforms = self.uniforms(&frame, time, size);

        // Resources: transients, scratch, buffers, pipelines.
        for t in &mut self.transients {
            if t.size != draw {
                *t = create_gpu_texture(&self.device, &self.texture_layout, &self.sampler, draw, true);
            }
        }
        while self.transients.len() < frame.transients as usize {
            self.transients.push(self.new_texture(draw, true));
        }
        if self.via_screen && self.screen.as_ref().is_none_or(|s| s.size != draw) {
            self.screen = Some(self.new_texture(draw, true));
        }
        let mut plans = Vec::with_capacity(frame.passes.len());
        for pass in &frame.passes {
            plans.push((!pass.effects.is_empty()).then(|| self.plan_effects(pass)));
        }
        let vbytes: &[u8] = bytemuck::cast_slice(&frame.vertices);
        let ibytes: &[u8] = bytemuck::cast_slice(&frame.indices);
        ensure_capacity(&self.device, &mut self.vbuf, vbytes.len() as u64);
        ensure_capacity(&self.device, &mut self.ibuf, ibytes.len() as u64);
        if ensure_capacity(&self.device, &mut self.ubuf, uniforms.globals.len() as u64) {
            self.globals_bg =
                uniform_bind_group(&self.device, &self.globals_layout, &self.ubuf, GLOBALS_SIZE);
        }
        if ensure_capacity(&self.device, &mut self.pbuf, uniforms.params.len() as u64) {
            self.params_bg = uniform_bind_group(&self.device, &self.params_layout, &self.pbuf, PARAMS_SIZE);
        }
        if ensure_capacity(&self.device, &mut self.particles.ubuf, uniforms.particles.len() as u64) {
            self.particles.bind_group = uniform_bind_group(
                &self.device,
                &self.particles.params_layout,
                &self.particles.ubuf,
                PARTICLE_PARAMS_SIZE,
            );
        }
        if !uniforms.particles.is_empty() {
            self.queue.write_buffer(&self.particles.ubuf, 0, &uniforms.particles);
        }
        self.queue.write_buffer(&self.vbuf, 0, vbytes);
        self.queue.write_buffer(&self.ibuf, 0, ibytes);
        self.queue.write_buffer(&self.ubuf, 0, &uniforms.globals);
        self.queue.write_buffer(&self.pbuf, 0, &uniforms.params);
        for pass in &frame.passes {
            let fmt = self.target_format(pass.target, capturing);
            let item_fmt = if pass.effects.is_empty() { fmt } else { RT_FORMAT };
            for item in &pass.items {
                if item.particles.is_some() {
                    let key = self.particle_key(item);
                    self.particle_pipeline(key, Blend::Mode(item.blend), item_fmt);
                    continue;
                }
                let shader = item.material.map_or(SPRITE_SHADER, |m| self.shader_index(m.shader));
                self.pipeline(shader, Blend::Mode(item.blend), item_fmt);
            }
            for (k, e) in pass.effects.iter().enumerate() {
                let f = if k + 1 == pass.effects.len() { fmt } else { RT_FORMAT };
                self.pipeline(self.shader_index(e.material.shader), Blend::Replace, f);
            }
        }
        if self.via_screen {
            self.pipeline(PRESENT_SHADER, Blend::Replace, self.out_format);
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.prepare_copies(&frame, &mut encoder);

        // Acquire the output.
        let surface_tex = match (&self.output, capturing) {
            (_, true) | (Output::Headless(_), _) => None,
            (Output::Surface { surface: None, .. }, _) => {
                self.frame = frame;
                return;
            }
            (Output::Surface { surface: Some(surface), config }, _) => match surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t) => Some(t),
                wgpu::CurrentSurfaceTexture::Suboptimal(_)
                | wgpu::CurrentSurfaceTexture::Outdated
                | wgpu::CurrentSurfaceTexture::Lost => {
                    surface.configure(&self.device, config);
                    self.frame = frame;
                    return;
                }
                other => {
                    log::debug!("skipping frame: {other:?}");
                    self.frame = frame;
                    return;
                }
            },
        };
        let surface_view = surface_tex.as_ref().map(|t| {
            t.texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(self.out_format),
                ..Default::default()
            })
        });
        let capture_view = capture.and_then(|(id, _)| match self.textures.get(id.0 as usize) {
            Some(Tex::Own(t)) => Some(&t.view),
            _ => None,
        });
        let screen = self.screen.as_ref().filter(|_| self.via_screen);
        let screen_view = match (capture_view, screen, &surface_view, &self.output) {
            (Some(v), ..) => v,
            (None, Some(s), _, _) => &s.view,
            (None, None, Some(v), _) => v,
            (None, None, None, Output::Headless(t)) => &t.view,
            _ => unreachable!("a surface output always has a view"),
        };

        let mut stats = FrameStats { vertices: frame.vertices.len() as u32, ..Default::default() };
        for (i, pass) in frame.passes.iter().enumerate() {
            let target_view = match pass.target {
                PassTarget::Surface => screen_view,
                PassTarget::Transient(k) => &self.transients[k as usize].view,
                PassTarget::Texture(id) => match self.textures.get(id.0 as usize) {
                    Some(Tex::Own(t)) if capture.is_none_or(|(c, _)| c != id) => &t.view,
                    _ => {
                        log::warn!("pass target {id:?} is not a render target");
                        continue;
                    }
                },
            };
            let globals = (i as u64 * self.align) as u32;
            let fmt = self.target_format(pass.target, capturing);
            match &plans[i] {
                None => self.draw_items(
                    &mut encoder,
                    target_view,
                    fmt,
                    pass,
                    globals,
                    (&uniforms.item_params[i], &uniforms.item_particles[i]),
                    &mut stats,
                ),
                Some(plan) => {
                    self.draw_items(
                        &mut encoder,
                        &self.scratch[plan.source].view,
                        RT_FORMAT,
                        pass,
                        globals,
                        (&uniforms.item_params[i], &uniforms.item_particles[i]),
                        &mut stats,
                    );
                    let image =
                        |img: usize| if img == 0 { plan.source } else { plan.outputs[img - 1].unwrap() };
                    for (k, effect) in pass.effects.iter().enumerate() {
                        let input = &self.scratch[image(effect_image(effect.input, k))];
                        let mask = match effect.mask_input {
                            Some(m) => &self.scratch[image(effect_image(m, k))].bind_group,
                            None => self.mask_bind_group(effect.material.mask),
                        };
                        let (dst, f) = match plan.outputs[k] {
                            Some(t) => (&self.scratch[t].view, RT_FORMAT),
                            None => (target_view, fmt),
                        };
                        self.draw_fullscreen(
                            &mut encoder,
                            dst,
                            f,
                            Fullscreen {
                                shader: self.shader_index(effect.material.shader),
                                input: &input.bind_group,
                                mask,
                                globals: uniforms.effect_globals[i][k],
                                param: uniforms.effect_params[i][k],
                            },
                            effect_quads[i][k].clone(),
                        );
                        stats.draw_calls += 1;
                        stats.passes += 1;
                    }
                }
            }
        }
        if let (Some(screen), Some(view)) = (screen, &surface_view) {
            let globals = (frame.passes.len() as u64 * self.align) as u32;
            self.draw_fullscreen(
                &mut encoder,
                view,
                self.out_format,
                Fullscreen {
                    shader: PRESENT_SHADER,
                    input: &screen.bind_group,
                    mask: &self.white_tex.bind_group,
                    globals,
                    param: uniforms.present_param,
                },
                present_quad,
            );
            stats.draw_calls += 1;
            stats.passes += 1;
        }
        self.queue.submit([encoder.finish()]);
        if let Some(t) = surface_tex {
            self.queue.present(t);
            self.presented = signature;
        }
        if !capturing {
            self.stats = stats;
        }
        self.frame = frame;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_items(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        pass: &Pass,
        globals: u32,
        (params, particle_params): (&[u32], &[u32]),
        stats: &mut FrameStats,
    ) {
        let load = match pass.clear {
            Some(c) => wgpu::LoadOp::Clear(wgpu::Color {
                r: c.r as f64,
                g: c.g as f64,
                b: c.b as f64,
                a: c.a as f64,
            }),
            None => wgpu::LoadOp::Load,
        };
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        stats.passes += 1;
        if pass.items.is_empty() {
            return;
        }
        rp.set_vertex_buffer(0, self.vbuf.slice(..));
        rp.set_index_buffer(self.ibuf.slice(..), wgpu::IndexFormat::Uint32);
        rp.set_bind_group(0, &self.globals_bg, &[globals]);

        // Second-level batching: consecutive items whose GPU state matches (e.g. different
        // textures on the same atlas page) and whose indices are contiguous become one call.
        let mut pending: Option<(&DrawItem, std::ops::Range<u32>, u32)> = None;
        let mut last_state = None;
        let own_target = match pass.target {
            PassTarget::Texture(id) => Some(TexRef::Texture(id)),
            PassTarget::Transient(k) => Some(TexRef::Transient(k)),
            PassTarget::Surface => None,
        };
        let mut particle_draws = 0;
        let mut flush = |rp: &mut wgpu::RenderPass,
                         p: &mut Option<(&DrawItem, std::ops::Range<u32>, u32)>| {
            if let Some((_, range, _)) = p.take() {
                rp.draw_indexed(range, 0, 0..1);
                stats.draw_calls += 1;
            }
        };
        for ((item, &param), &particle_param) in pass.items.iter().zip(params).zip(particle_params) {
            if let Some(pd) = &item.particles {
                let Some(Some(buf)) = self.particles.buffers.get(pd.buffer.0 as usize) else { continue };
                flush(&mut rp, &mut pending);
                let key = match item.material {
                    Some(m) => {
                        let i = self.shader_index(m.shader);
                        if self.particles.modules.get(&i).is_some_and(|m| m.is_some()) {
                            i
                        } else {
                            PARTICLE_DEFAULT
                        }
                    }
                    None => PARTICLE_DEFAULT,
                };
                let Some(pipeline) = self.particles.pipelines.get(&(key, Blend::Mode(item.blend), format))
                else {
                    continue;
                };
                rp.set_pipeline(pipeline);
                rp.set_bind_group(1, self.texture_bind_group(item), &[]);
                rp.set_bind_group(2, &self.particles.bind_group, &[particle_param]);
                rp.set_bind_group(3, self.mask_bind_group(item.material.and_then(|m| m.mask)), &[]);
                let [x, y, w, h] = item.clip.unwrap_or([0, 0, pass.size.x, pass.size.y]);
                rp.set_scissor_rect(x, y, w, h);
                rp.set_vertex_buffer(0, buf.slice(..));
                rp.draw(0..6, 0..pd.count);
                rp.set_vertex_buffer(0, self.vbuf.slice(..));
                last_state = None;
                particle_draws += 1;
                continue;
            }
            if own_target == Some(item.texture) {
                if !self.warned_feedback {
                    log::warn!("a render target cannot draw itself; skipping");
                }
                continue;
            }
            if let Some([_, _, w, h]) = item.clip
                && (w == 0 || h == 0)
            {
                continue;
            }
            let shader = item.material.map_or(SPRITE_SHADER, |m| self.shader_index(m.shader));
            let bg = self.texture_bind_group(item);
            let mask = self.mask_bind_group(item.material.and_then(|m| m.mask));
            let state = (shader, item.blend, bg as *const _, mask as *const _, param, item.clip);
            if let Some((_, range, _)) = &mut pending
                && last_state == Some(state)
                && range.end == item.indices.start
            {
                range.end = item.indices.end;
                continue;
            }
            flush(&mut rp, &mut pending);
            if last_state != Some(state) {
                rp.set_pipeline(&self.pipelines[&(shader, Blend::Mode(item.blend), format)]);
                rp.set_bind_group(1, bg, &[]);
                rp.set_bind_group(2, &self.params_bg, &[param * self.align as u32]);
                rp.set_bind_group(3, mask, &[]);
                let [x, y, w, h] = item.clip.unwrap_or([0, 0, pass.size.x, pass.size.y]);
                rp.set_scissor_rect(x, y, w, h);
                last_state = Some(state);
            }
            pending = Some((item, item.indices.clone(), param));
        }
        flush(&mut rp, &mut pending);
        stats.draw_calls += particle_draws;
    }

    fn draw_fullscreen(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        f: Fullscreen,
        quad: std::ops::Range<u32>,
    ) {
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&self.pipelines[&(f.shader, Blend::Replace, format)]);
        rp.set_vertex_buffer(0, self.vbuf.slice(..));
        rp.set_index_buffer(self.ibuf.slice(..), wgpu::IndexFormat::Uint32);
        rp.set_bind_group(0, &self.globals_bg, &[f.globals]);
        rp.set_bind_group(1, f.input, &[]);
        rp.set_bind_group(2, &self.params_bg, &[f.param * self.align as u32]);
        rp.set_bind_group(3, f.mask, &[]);
        rp.draw_indexed(quad, 0, 0..1);
    }

    /// Starts copying a render target or unpacked texture back to the CPU. Finish it with
    /// [`Renderer::poll_readback`]; browsers deliver the pixels a frame or more later.
    pub fn read_texture(&self, id: TextureId) -> Option<Readback> {
        let Some(Tex::Own(tex)) = self.textures.get(id.0 as usize) else { return None };
        Some(self.start_readback(tex))
    }

    fn start_readback(&self, tex: &GpuTexture) -> Readback {
        let (w, h) = (tex.size.x, tex.size.y);
        let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        let state = Arc::new(AtomicU8::new(0));
        let done = state.clone();
        buffer.map_async(wgpu::MapMode::Read, .., move |r| {
            done.store(if r.is_ok() { 1 } else { 2 }, Ordering::Release)
        });
        Readback { buffer, size: tex.size, row, state }
    }

    /// The pixels of a [`Readback`] (premultiplied sRGB RGBA8) once they arrived, or `None`
    /// while it is pending. `wait` blocks until then (native only; ignored on the web).
    pub fn poll_readback(&self, rb: &Readback, wait: bool) -> Option<Result<Image, String>> {
        let poll = if wait && !cfg!(target_arch = "wasm32") {
            wgpu::PollType::wait_indefinitely()
        } else {
            wgpu::PollType::Poll
        };
        let _ = self.device.poll(poll);
        match rb.state.load(Ordering::Acquire) {
            0 => None,
            2 => Some(Err("reading the texture back failed".into())),
            _ => {
                let data = match rb.buffer.get_mapped_range(..) {
                    Ok(d) => d,
                    Err(e) => return Some(Err(e.to_string())),
                };
                let (w, h) = (rb.size.x as usize, rb.size.y as usize);
                let mut pixels = Vec::with_capacity(w * h * 4);
                for y in 0..h {
                    pixels.extend_from_slice(&data[y * rb.row as usize..][..w * 4]);
                }
                Some(Ok(Image { width: rb.size.x, height: rb.size.y, pixels }))
            }
        }
    }

    /// Reads back the headless output (premultiplied sRGB RGBA8). Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_pixels(&self) -> Option<Image> {
        let Output::Headless(tex) = &self.output else { return None };
        let rb = self.start_readback(tex);
        self.poll_readback(&rb, true)?.ok()
    }
}

/// A texture copy on its way back to the CPU (see [`Renderer::read_texture`]).
pub struct Readback {
    buffer: wgpu::Buffer,
    size: UVec2,
    row: u32,
    /// 0 pending, 1 mapped, 2 failed.
    state: Arc<AtomicU8>,
}

/// Bindings of a full-target draw (effects, present).
struct Fullscreen<'a> {
    shader: u32,
    input: &'a wgpu::BindGroup,
    mask: &'a wgpu::BindGroup,
    globals: u32,
    param: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kulisa_core::{Node, ScaleMode, Scene, Vec2, Viewport};

    fn frame_of(r: &Renderer, s: &Scene, v: &Viewport) -> Frame {
        let mut f = Frame::default();
        kulisa_core::extract(s, &v.layout(r.size), r.size, &mut f);
        f
    }

    #[test]
    fn frames_that_look_the_same_have_one_signature() {
        let mut r = match pollster::block_on(Renderer::headless(64, 64)) {
            Ok(r) => r,
            Err(e) if std::env::var_os("KULISA_REQUIRE_GPU").is_some() => panic!("no GPU adapter: {e}"),
            Err(_) => return,
        };
        let mut s = Scene::new(Vec2::splat(64.0));
        let v = Viewport::new(64.0, 64.0, ScaleMode::Expand);
        let tex = r.create_texture(&Image::solid(4, 4, [255, 0, 0, 255]));
        s.add(s.root(), Node::sprite(tex, Vec2::new(16.0, 8.0)));
        let first = r.signature(&frame_of(&r, &s, &v));
        assert_eq!(first, r.signature(&frame_of(&r, &s, &v)), "nothing changed");
        assert!(!reads_time(&frame_of(&r, &s, &v)));
        // New pixels in a texture, or a new sprite, change it.
        r.replace_texture(tex, &Image::solid(4, 4, [0, 255, 0, 255]));
        let repainted = r.signature(&frame_of(&r, &s, &v));
        assert_ne!(first, repainted);
        s.add(s.root(), Node::sprite(tex, Vec2::new(4.0, 4.0)).at(30.0, 30.0));
        assert_ne!(repainted, r.signature(&frame_of(&r, &s, &v)));
    }
}
