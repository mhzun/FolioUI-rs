//! P0 冒烟验证。
//!
//! ```text
//! cargo run -p folio-smoke -- raster [out.png]   # 离屏 CPU 光栅：验证预编译可链接 + SkParagraph 中文排版
//! cargo run -p folio-smoke -- d3d [frames]      # D3D12 窗口：验证 Ganesh D3D 后端 + 交换链；给定帧数后自动退出
//! ```
//!
//! 预编译 Skia 二进制（`skia-safe =0.158.0`，feature = 默认 + `d3d` + `textlayout`）：
//!
//! ```text
//! https://github.com/rust-skia/skia-binaries/releases/download/0.158.0/skia-binaries-92f4495fa0fd94959e3b-x86_64-pc-windows-msvc-d3d-ganesh-jpegd-jpege-pdf-textlayout.tar.gz
//! sha256 = DFF22A95E2B182B425B99257DB7F4F1655656E1BA4128D09B30C4E2C903F8607（23,059,049 字节）
//! ```

use anyhow::{anyhow, Result};
use skia_safe::{
    image_filters::{drop_shadow, CropRect},
    textlayout::{FontCollection, ParagraphBuilder, ParagraphStyle, TextStyle},
    Color, Color4f, FontMgr, Paint, Rect, RRect, Vector,
};

const WIDTH: i32 = 1440;
const HEIGHT: i32 = 1000;

fn main() -> Result<()> {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "raster".to_string());
    match mode.as_str() {
        "raster" => raster(),
        "d3d" => {
            let frames = std::env::args()
                .nth(2)
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|v| *v > 0);
            d3d::run(frames)
        }
        other => Err(anyhow!("unknown mode: {other} (expected raster | d3d)")),
    }
}

fn raster() -> Result<()> {
    let mut surface = skia_safe::surfaces::raster_n32_premul((WIDTH, HEIGHT))
        .ok_or_else(|| anyhow!("failed to create raster surface"))?;
    draw_scene(surface.canvas());

    let image = surface.image_snapshot();
    let data = image
        .encode(
            Option::<&mut skia_safe::gpu::DirectContext>::None,
            skia_safe::EncodedImageFormat::PNG,
            None,
        )
        .ok_or_else(|| anyhow!("failed to encode PNG"))?;
    let out = std::env::args().nth(2).unwrap_or_else(|| "smoke.png".to_string());
    std::fs::write(&out, data.as_bytes())?;
    println!("raster ok -> {out} ({WIDTH}x{HEIGHT})");
    Ok(())
}

/// 画一个最小场景：背景 + 带阴影的圆角卡片 + 品牌色按钮 + 中文段落。
fn draw_scene(canvas: &skia_safe::Canvas) {
    canvas.clear(Color::from_argb(255, 245, 245, 244));

    // 卡片：圆角 + 阴影（验证模糊滤镜可用）
    let card_rect = Rect::from_xywh(40.0, 40.0, 520.0, 132.0);
    let mut card = Paint::default();
    card.set_anti_alias(true);
    card.set_color(Color::WHITE);
    card.set_image_filter(drop_shadow(
        Vector::new(0.0, 6.0),
        (12.0, 12.0),
        Color4f::new(0.0, 0.0, 0.0, 0.16),
        None,
        None,
        CropRect::default(),
    ));
    canvas.draw_rrect(RRect::new_rect_xy(card_rect, 14.0, 14.0), &card);

    // 品牌色按钮
    let mut brand = Paint::default();
    brand.set_anti_alias(true);
    brand.set_color(Color::from_argb(255, 229, 115, 15));
    canvas.draw_rrect(
        RRect::new_rect_xy(Rect::from_xywh(60.0, 116.0, 96.0, 34.0), 9.0, 9.0),
        &brand,
    );

    // 文本：SkParagraph + 字体回退（Segoe UI -> Microsoft YaHei UI）
    let font_mgr = FontMgr::new();
    let mut collection = FontCollection::new();
    collection.set_default_font_manager(font_mgr, None);

    let mut para_style = ParagraphStyle::new();
    let mut text_style = TextStyle::new();
    text_style.set_font_families(&["Segoe UI", "Microsoft YaHei UI"]);
    text_style.set_font_size(15.0);
    text_style.set_color(Color::from_argb(255, 28, 25, 23));
    para_style.set_text_style(&text_style);

    let mut builder = ParagraphBuilder::new(&para_style, collection);
    builder.push_style(&text_style);
    builder.add_text("FolioUI 原生冒烟测试 · 中文字体回退 · ¥1,234.56 · tabular-nums");
    let mut paragraph = builder.build();
    paragraph.layout(480.0);
    paragraph.paint(canvas, (60.0, 62.0));

    let mut button_style = TextStyle::new();
    button_style.set_font_families(&["Segoe UI", "Microsoft YaHei UI"]);
    button_style.set_font_size(13.0);
    button_style.set_color(Color::WHITE);
    let mut button_para_style = ParagraphStyle::new();
    button_para_style.set_text_style(&button_style);
    let mut collection2 = FontCollection::new();
    collection2.set_default_font_manager(FontMgr::new(), None);
    let mut builder2 = ParagraphBuilder::new(&button_para_style, collection2);
    builder2.push_style(&button_style);
    builder2.add_text("主要操作");
    let mut p2 = builder2.build();
    p2.layout(96.0);
    p2.paint(canvas, (72.0, 124.0));

    let lines = paragraph.get_line_metrics();
    println!("paragraph lines: {}", lines.len());
}

mod d3d {
    use anyhow::{anyhow, Result};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use skia_safe::{
        gpu::{
            self,
            d3d::{BackendContext, TextureResourceInfo},
            surfaces, DirectContext, Protected, SurfaceOrigin,
        },
        ColorType, Surface,
    };
    use windows::{
        core::Interface,
        Win32::{
            Foundation::HWND,
            Graphics::{
                Direct3D::D3D_FEATURE_LEVEL_11_0,
                Direct3D12::{D3D12CreateDevice, D3D12_RESOURCE_STATE_COMMON, ID3D12Device},
                Dxgi::{
                    Common::{
                        DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
                        DXGI_STANDARD_MULTISAMPLE_QUALITY_PATTERN,
                    },
                    CreateDXGIFactory1, DXGI_ADAPTER_FLAG, DXGI_ADAPTER_FLAG_NONE,
                    DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC1,
                    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter1, IDXGIFactory4, IDXGISwapChain3,
                },
            },
        },
    };
    use winit::{
        application::ApplicationHandler,
        dpi::LogicalSize,
        event::WindowEvent,
        event_loop::{ActiveEventLoop, EventLoop},
        keyboard::{Key, NamedKey},
        window::{Window, WindowAttributes, WindowId},
    };

    const BUFFER_COUNT: usize = 2;

    pub struct Gpu {
        swap_chain: IDXGISwapChain3,
        direct_context: DirectContext,
        surfaces: Vec<(Surface, gpu::BackendRenderTarget)>,
        width: u32,
        height: u32,
    }

    impl Gpu {
        pub fn new(hwnd: HWND, width: u32, height: u32) -> Result<Self> {
            let factory: IDXGIFactory4 = unsafe { CreateDXGIFactory1() }?;
            let (adapter, device) = hardware_adapter_and_device(&factory)?;
            let queue = unsafe { device.CreateCommandQueue(&Default::default()) }?;

            let backend_context = BackendContext {
                adapter,
                device,
                queue,
                memory_allocator: None,
                protected_context: Protected::No,
            };
            let direct_context = unsafe { gpu::direct_contexts::make_d3d(&backend_context, None) }
                .ok_or_else(|| anyhow!("make_d3d failed"))?;

            let swap_chain: IDXGISwapChain3 = unsafe {
                factory.CreateSwapChainForHwnd(
                    &backend_context.queue,
                    hwnd,
                    &DXGI_SWAP_CHAIN_DESC1 {
                        Width: width,
                        Height: height,
                        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                        BufferCount: BUFFER_COUNT as u32,
                        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        ..Default::default()
                    },
                    None,
                    None,
                )
            }?
            .cast()?;

            let mut gpu = Self {
                swap_chain,
                direct_context,
                surfaces: Vec::with_capacity(BUFFER_COUNT),
                width,
                height,
            };
            gpu.build_surfaces()?;
            Ok(gpu)
        }

        fn build_surfaces(&mut self) -> Result<()> {
            self.surfaces.clear();
            for i in 0..BUFFER_COUNT as u32 {
                let resource = unsafe { self.swap_chain.GetBuffer(i) }?;
                let backend_render_target = gpu::backend_render_targets::make_d3d(
                    (self.width as i32, self.height as i32),
                    &TextureResourceInfo {
                        resource,
                        alloc: None,
                        resource_state: D3D12_RESOURCE_STATE_COMMON,
                        format: DXGI_FORMAT_R8G8B8A8_UNORM,
                        sample_count: 1,
                        level_count: 0,
                        sample_quality_pattern: DXGI_STANDARD_MULTISAMPLE_QUALITY_PATTERN,
                        protected: Protected::No,
                    },
                );
                let surface = surfaces::wrap_backend_render_target(
                    &mut self.direct_context,
                    &backend_render_target,
                    SurfaceOrigin::BottomLeft,
                    ColorType::RGBA8888,
                    None,
                    None,
                )
                .ok_or_else(|| anyhow!("wrap_backend_render_target failed"))?;
                self.surfaces.push((surface, backend_render_target));
            }
            Ok(())
        }

        pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
            if width == 0 || height == 0 || (width == self.width && height == self.height) {
                return Ok(());
            }
            self.surfaces.clear();
            unsafe {
                self.swap_chain
                    .ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))
            }?;
            self.width = width;
            self.height = height;
            self.build_surfaces()
        }

        pub fn render(&mut self, draw: impl FnOnce(&skia_safe::Canvas)) -> Result<()> {
            let index = unsafe { self.swap_chain.GetCurrentBackBufferIndex() } as usize;
            let (surface, _) = &mut self.surfaces[index];
            draw(surface.canvas());
            if let Err(err) = self.direct_context.flush_and_submit_surface(surface, None) {
                return Err(anyhow!("flush_and_submit_surface failed: {err}"));
            }
            unsafe { self.swap_chain.Present(1, DXGI_PRESENT::default()) }.ok()?;
            Ok(())
        }
    }

    fn hardware_adapter_and_device(
        factory: &IDXGIFactory4,
    ) -> Result<(IDXGIAdapter1, ID3D12Device)> {
        for i in 0.. {
            let adapter = match unsafe { factory.EnumAdapters1(i) } {
                Ok(a) => a,
                Err(_) => break,
            };
            let desc = unsafe { adapter.GetDesc1() }?;
            if (DXGI_ADAPTER_FLAG(desc.Flags as i32) & DXGI_ADAPTER_FLAG_SOFTWARE)
                != DXGI_ADAPTER_FLAG_NONE
            {
                continue;
            }
            let mut device: Option<ID3D12Device> = None;
            if unsafe { D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device) }.is_ok() {
                if let Some(device) = device {
                    return Ok((adapter, device));
                }
            }
        }
        Err(anyhow!("no hardware D3D12 adapter found"))
    }

    fn hwnd_of(window: &Window) -> Result<HWND> {
        let handle = window.window_handle()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(h) => Ok(HWND(h.hwnd.get() as *mut _)),
            _ => Err(anyhow!("unsupported window handle")),
        }
    }

    struct App {
        window: Option<Window>,
        gpu: Option<Gpu>,
        rendered: u32,
        exit_after: Option<u32>,
    }

    impl ApplicationHandler for App {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            let attrs = WindowAttributes::default()
                .with_title("folio-smoke (D3D12 + Skia)")
                .with_inner_size(LogicalSize::new(super::WIDTH as f64, super::HEIGHT as f64));
            let window = event_loop.create_window(attrs).expect("create window");
            let hwnd = hwnd_of(&window).expect("hwnd");
            let size = window.inner_size();
            let gpu = Gpu::new(hwnd, size.width, size.height).expect("gpu init");
            println!("d3d ok: {}x{}", size.width, size.height);
            window.request_redraw();
            self.window = Some(window);
            self.gpu = Some(gpu);
        }

        fn window_event(
            &mut self,
            event_loop: &ActiveEventLoop,
            _window_id: WindowId,
            event: WindowEvent,
        ) {
            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::KeyboardInput { event, .. } => {
                    if event.logical_key == Key::Named(NamedKey::Escape) {
                        event_loop.exit();
                    }
                }
                WindowEvent::Resized(size) => {
                    if let Some(gpu) = self.gpu.as_mut() {
                        if let Err(err) = gpu.resize(size.width, size.height) {
                            eprintln!("resize failed: {err}");
                        }
                    }
                    if let Some(window) = self.window.as_ref() {
                        window.request_redraw();
                    }
                }
                WindowEvent::RedrawRequested => {
                    if let Some(gpu) = self.gpu.as_mut() {
                        if let Err(err) = gpu.render(super::draw_scene) {
                            eprintln!("render failed: {err}");
                        } else {
                            self.rendered += 1;
                            match self.exit_after {
                                Some(limit) if self.rendered >= limit => {
                                    println!("rendered {} frames", self.rendered);
                                    event_loop.exit();
                                }
                                Some(_) => {
                                    if let Some(window) = self.window.as_ref() {
                                        window.request_redraw();
                                    }
                                }
                                None => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub fn run(exit_after: Option<u32>) -> Result<()> {
        let event_loop = EventLoop::new()?;
        let mut app = App {
            window: None,
            gpu: None,
            rendered: 0,
            exit_after,
        };
        event_loop.run_app(&mut app)?;
        Ok(())
    }
}
