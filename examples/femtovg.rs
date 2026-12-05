#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::{path::PathBuf, sync::Arc};

use femtovg::Canvas;
use femtovg::{Color, renderer::WGPURenderer};
use pdf_document::document::PdfDocument;
use pdf_document::reader::PdfReader;
use pdf_graphics_femtovg::femtovg_canvas_backend::CanvasImpl;
use pdf_renderer::PdfRenderer;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::EventLoop,
    window::{Window, WindowAttributes},
};

pub trait AppRenderer {
    fn on_init(&mut self);

    fn on_render(&mut self, canvas: &mut Canvas<WGPURenderer>, renderer: &PdfRenderer);
}

pub struct App {
    width: u32,
    height: u32,
    keep_flushing: bool,
    renderer: Option<PdfRenderer>,
}

impl App {
    pub fn new(width: u32, height: u32, keep_flushing: bool, document: PdfDocument) -> Self {
        App {
            width,
            height,
            keep_flushing,
            renderer: Some(PdfRenderer::new(document)),
        }
    }

    pub async fn run<T: AppRenderer>(&mut self, mut render: T) {
        let el = EventLoop::new().expect("Failed to create event loop");

        let window_attributes = WindowAttributes::default()
            .with_inner_size(LogicalSize::new(self.width, self.height))
            .with_title("Hello");

        // Use winit's new window creation API, similar to skia.rs
        #[allow(
            deprecated,
            reason = "moving this example onto ApplicationHandler is a separate restructure"
        )]
        let window = el
            .create_window(window_attributes)
            .expect("Failed to create window");
        let window = Arc::new(window);

        let backends = wgpu::Backends::from_env().unwrap_or_default();
        let dx12_shader_compiler = wgpu::Dx12Compiler::from_env().unwrap_or_default();
        let gles_minor_version = wgpu::Gles3MinorVersion::from_env().unwrap_or_default();

        let instance = wgpu::util::new_instance_with_webgpu_detection(&wgpu::InstanceDescriptor {
            backends,
            flags: wgpu::InstanceFlags::from_build_config().with_env(),
            backend_options: wgpu::BackendOptions {
                dx12: wgpu::Dx12BackendOptions {
                    shader_compiler: dx12_shader_compiler,
                },
                gl: wgpu::GlBackendOptions { gles_minor_version },
            },
        })
        .await;

        let surface = instance.create_surface(window.clone()).unwrap();

        let adapter = wgpu::util::initialize_adapter_from_env_or_default(&instance, Some(&surface))
            .await
            .expect("Failed to find an appropriate adapter");

        // Create the logical device and command queue
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: None,
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                        .using_resolution(adapter.limits()),
                    memory_hints: wgpu::MemoryHints::MemoryUsage,
                },
                None,
            )
            .await
            .expect("Failed to create device");

        let mut surface_config = surface
            .get_default_config(&adapter, self.width, self.height)
            .unwrap();

        let swapchain_capabilities = surface.get_capabilities(&adapter);
        let swapchain_format = swapchain_capabilities
            .formats
            .iter()
            .find(|f| !f.is_srgb())
            .copied()
            .unwrap_or_else(|| swapchain_capabilities.formats[0]);
        surface_config.format = swapchain_format;
        surface.configure(&device, &surface_config);

        let renderer = WGPURenderer::new(device, queue.clone());
        let mut canvas = Canvas::new(renderer).expect("Cannot create canvas");
        canvas.set_size(self.width, self.height, 2.0);
        render.on_init();

        struct Application<T: AppRenderer> {
            render: T,
            canvas: Canvas<WGPURenderer>,
            surface: wgpu::Surface<'static>,
            queue: wgpu::Queue,
            renderer: PdfRenderer,
            keep_flushing: bool,
            window: Arc<Window>,
        }

        impl<T: AppRenderer> ApplicationHandler for Application<T> {
            fn window_event(
                &mut self,
                event_loop: &winit::event_loop::ActiveEventLoop,
                _window_id: winit::window::WindowId,
                event: WindowEvent,
            ) {
                match event {
                    WindowEvent::CloseRequested => {
                        event_loop.exit();
                    }
                    WindowEvent::RedrawRequested => {
                        self.render.on_render(&mut self.canvas, &self.renderer);

                        let frame = self
                            .surface
                            .get_current_texture()
                            .expect("unable to get next texture from swapchain");

                        let commands = self.canvas.flush_to_surface(&frame.texture);
                        self.queue.submit(Some(commands));
                        frame.present();
                    }
                    _ => {}
                }
            }

            fn new_events(
                &mut self,
                event_loop: &winit::event_loop::ActiveEventLoop,
                _cause: winit::event::StartCause,
            ) {
                if self.keep_flushing {
                    self.window.request_redraw();
                } else {
                    event_loop.exit();
                }
            }

            fn resumed(&mut self, _event_loop: &winit::event_loop::ActiveEventLoop) {}
        }

        let mut application = Application {
            render,
            canvas,
            surface,
            queue,
            renderer: self
                .renderer
                .take()
                .expect("renderer must be initialized before run"),
            keep_flushing: self.keep_flushing,
            window: window.clone(),
        };

        el.run_app(&mut application).expect("run() failed");
    }
}

struct Renderer2 {}

impl AppRenderer for Renderer2 {
    fn on_init(&mut self) {}

    fn on_render(&mut self, canvas: &mut Canvas<WGPURenderer>, renderer: &PdfRenderer) {
        canvas.clear_rect(0, 0, 595, 842, Color::rgbf(1.0, 1.0, 1.0));
        canvas.save();

        let mut canvas_impl = CanvasImpl { canvas };
        let _ = renderer.render(&mut canvas_impl, 0);
        canvas.restore();
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    eprintln!(
        "PDF annotations are unsupported in the FemtoVG viewer; use web-canvas for annotation presentation and interaction."
    );
    let pdf_path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "usage: femtovg <path-to-pdf>",
            )
        })?;
    let input = std::fs::read(pdf_path)?;
    let document = PdfReader.read_from_bytes(input, None)?;

    let mut app = App::new(595, 842, true, document);
    let rend = Renderer2 {};

    futures::executor::block_on(app.run(rend));
    Ok(())
}
