//! Day 2: a custom wesl post-process pass (two-tone cel + luminance-edge outline) through kiss3d's
//! public `PostProcessingEffect` hook. Shader goes through the `wesl` compiler (imports + `@if`).

use image::{ImageBuffer, Rgb};
use kiss3d::context::Context;
use kiss3d::post_processing::{PostProcessingContext, PostProcessingEffect};
use kiss3d::prelude::*;
use kiss3d::resource::RenderTarget;

pub fn compile(outline: bool) -> String {
    let mut r = wesl::VirtualResolver::new();
    r.add_module("package::cel_math".parse().unwrap(), include_str!("cel_math.wesl").into());
    r.add_module("package::cel".parse().unwrap(), include_str!("cel.wesl").into());
    let mut w = wesl::Wesl::new("").set_custom_resolver(r);
    w.set_options(wesl::CompileOptions { validate: false, ..Default::default() }); // naga validates at module creation
    w.set_feature("outline", outline);
    w.compile(&"package::cel".parse().unwrap()).unwrap_or_else(|e| panic!("wesl: {e}")).to_string()
}

pub struct CelOutline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    quad: wgpu::Buffer,
}

impl CelOutline {
    pub fn new(outline: bool) -> Self {
        let c = Context::get();
        let tex = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let layout = c.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cel_bgl"),
            entries: &[
                tex(0, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                tex(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let pl = c.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("cel_pl"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let shader = c.create_shader_module(Some("cel"), &compile(outline));
        let vbl = wgpu::VertexBufferLayout {
            array_stride: 8,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x2 }],
        };
        let pipeline = c.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cel_pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), buffers: &[Some(vbl)], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState { format: c.surface_format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let verts: Vec<u8> = [-1f32, -1., 1., -1., -1., 1., 1., 1.].iter().flat_map(|v| v.to_ne_bytes()).collect();
        let quad = c.create_buffer_init(Some("cel_quad"), &verts, wgpu::BufferUsages::VERTEX);
        Self { pipeline, layout, quad }
    }
}

impl PostProcessingEffect for CelOutline {
    fn update(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32) {}

    fn draw(&mut self, target: &RenderTarget, ctx: &mut PostProcessingContext) {
        let RenderTarget::Offscreen(o) = target else { return };
        let bg = Context::get().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cel_bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&o.color_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&o.sampler) },
            ],
        });
        let mut rp = ctx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cel_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: ctx.output_view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&self.pipeline);
        rp.set_bind_group(0, &bg, &[]);
        rp.set_vertex_buffer(0, self.quad.slice(..));
        rp.draw(0..4, 0..1);
    }
}

pub fn render_cel(surface: &mut OffscreenSurface, scene: &mut SceneNode3d, cam: &mut impl Camera3d) -> ImageBuffer<Rgb<u8>, Vec<u8>> {
    let mut fx = CelOutline::new(true);
    kiss3d::pollster::block_on(surface.render(Some(scene), None, Some(cam), None, None, Some(&mut fx)));
    surface.snap_image()
}
