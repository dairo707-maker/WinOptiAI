//! Vista previa de imagenes y PDF con las APIs de Windows (WinRT), sin dependencias externas.
//!
//! - PDF: `Windows.Data.Pdf` (el motor del visor de Windows), una pagina a la vez.
//! - Imagenes: `Windows.Graphics.Imaging` (WIC): JPEG, PNG, GIF, BMP, TIFF, ICO y, si Windows
//!   tiene el codec, WebP, HEIC y AVIF. Respeta la orientacion EXIF y escala al decodificar.
//!
//! Las funciones BLOQUEAN hasta terminar: llamarlas solo desde un hilo trabajador (con
//! [`WinRtThread`]), nunca desde el hilo de la interfaz. Antes de tocar el archivo comprueban que
//! sea local y no solo-nube: nunca hidratan OneDrive ni abren rutas de red (fuga NTLM). Cada
//! llamada abre el archivo, dibuja y lo suelta: no queda abierto (mover a Cuarentena no falla).

use std::path::Path;

use windows::core::{Interface, PCWSTR};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Storage::Streams::{IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::WinRT::CreateRandomAccessStreamOnFile;
use windows::UI::Color;

use crate::fs::{is_cloud_only_file, is_local_disk_path, to_wide_null};

/// `Windows.Storage.FileAccessMode.Read`.
const FILE_ACCESS_READ: u32 = 0;
/// `HRESULT_FROM_WIN32(ERROR_WRONG_PASSWORD)`: PDF protegido con contrasena.
const HR_WRONG_PASSWORD: i32 = 0x8007_052B_u32 as i32;
/// Tope de pixeles de origen (80 MP): una imagen gigante no reserva cientos de MB.
pub const MAX_SOURCE_PIXELS: u64 = 80_000_000;
/// Lado mayor maximo de lo que se devuelve (textura de la interfaz).
pub const MAX_OUTPUT_SIDE: u32 = 4096;

const UNSUPPORTED_IMAGE: &str =
    "Windows no reconoce este formato de imagen (o le falta el códec): ábrela con su app.";

/// Pixeles RGBA8 sin premultiplicar, fila por fila, de arriba hacia abajo.
#[derive(Debug, Clone)]
pub struct RenderedImage {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl RenderedImage {
    /// Color `[r, g, b, a]` del pixel `(x, y)`.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.rgba.get(i..i + 4).map(|p| [p[0], p[1], p[2], p[3]])
    }
}

#[derive(Debug, Clone)]
pub struct PdfPageImage {
    pub image: RenderedImage,
    /// Pagina dibujada (0 = primera; se ajusta si se pidio una fuera de rango).
    pub page_index: u32,
    pub page_count: u32,
}

/// COM en modo MTA en el hilo trabajador mientras viva (las APIs de PDF e imagen son WinRT).
pub struct WinRtThread {
    need_uninit: bool,
}

impl WinRtThread {
    pub fn enter() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // S_OK y S_FALSE se equilibran con CoUninitialize; RPC_E_CHANGED_MODE no.
        Self {
            need_uninit: hr.is_ok(),
        }
    }
}

impl Drop for WinRtThread {
    fn drop(&mut self) {
        if self.need_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

/// Motivo por el que un archivo no se previsualiza, o `None` si se puede.
pub fn preview_block_reason(path: &Path) -> Option<&'static str> {
    if !is_local_disk_path(&path.to_string_lossy()) {
        return Some("Solo se previsualizan archivos de discos locales.");
    }
    if !path.is_file() {
        return Some("El archivo ya no existe.");
    }
    if is_cloud_only_file(path) {
        return Some("El archivo está solo en la nube (OneDrive): abrirlo lo descargaría.");
    }
    None
}

/// Escala (sin agrandar) para que `src` quepa en la caja `box_w` x `box_h`.
pub fn fit_scale(src_w: u32, src_h: u32, box_w: u32, box_h: u32) -> f64 {
    let bw = f64::from(box_w.clamp(1, MAX_OUTPUT_SIDE));
    let bh = f64::from(box_h.clamp(1, MAX_OUTPUT_SIDE));
    (bw / f64::from(src_w.max(1)))
        .min(bh / f64::from(src_h.max(1)))
        .min(1.0)
}

/// Tamano en pixeles de una pagina de `page_w` x `page_h` (DIP) ajustada a `target_w` de ancho
/// sin pasar de `max_h` de alto (una pagina muy alta se achica).
pub fn fit_page(page_w: f32, page_h: f32, target_w: u32, max_h: u32) -> (u32, u32) {
    let pw = f64::from(page_w.max(1.0));
    let ph = f64::from(page_h.max(1.0));
    let tw = f64::from(target_w.clamp(16, MAX_OUTPUT_SIDE));
    let mh = f64::from(max_h.clamp(16, MAX_OUTPUT_SIDE));
    let mut scale = tw / pw;
    if ph * scale > mh {
        scale = mh / ph;
    }
    (
        ((pw * scale).round() as u32).max(1),
        ((ph * scale).round() as u32).max(1),
    )
}

fn short_message(e: &windows::core::Error) -> String {
    let msg = e.message().trim().to_string();
    if msg.is_empty() {
        format!("código {:#010X}", e.code().0)
    } else {
        msg
    }
}

fn fail(e: windows::core::Error) -> String {
    format!(
        "Windows no pudo preparar la vista previa: {}",
        short_message(&e)
    )
}

fn open_read_stream(path: &Path) -> Result<IRandomAccessStream, String> {
    let wide = to_wide_null(path);
    unsafe {
        CreateRandomAccessStreamOnFile::<_, IRandomAccessStream>(
            PCWSTR(wide.as_ptr()),
            FILE_ACCESS_READ,
        )
    }
    .map_err(|e| format!("No se pudo abrir el archivo: {}", short_message(&e)))
}

fn decode_stream(
    stream: &IRandomAccessStream,
    max_w: u32,
    max_h: u32,
) -> Result<RenderedImage, String> {
    let decoder = BitmapDecoder::CreateAsync(stream)
        .and_then(|op| op.get())
        .map_err(|_| UNSUPPORTED_IMAGE.to_string())?;
    let src_w = decoder.PixelWidth().map_err(fail)?;
    let src_h = decoder.PixelHeight().map_err(fail)?;
    let oriented_w = decoder.OrientedPixelWidth().map_err(fail)?;
    let oriented_h = decoder.OrientedPixelHeight().map_err(fail)?;
    if src_w == 0 || src_h == 0 {
        return Err("La imagen está vacía.".to_string());
    }
    if u64::from(src_w) * u64::from(src_h) > MAX_SOURCE_PIXELS {
        return Err(format!(
            "Imagen demasiado grande para la vista previa ({src_w} x {src_h} px): ábrela con su app."
        ));
    }

    // La escala se calcula sobre la imagen ya girada (EXIF), pero `BitmapTransform` la recibe en
    // el espacio de origen: el giro de 90 o 270 grados se aplica despues e intercambia los lados.
    let scale = fit_scale(oriented_w, oriented_h, max_w, max_h);
    let scaled_w = ((f64::from(src_w) * scale).round() as u32).max(1);
    let scaled_h = ((f64::from(src_h) * scale).round() as u32).max(1);
    let rotated = oriented_w != src_w || oriented_h != src_h;
    let (out_w, out_h) = if rotated {
        (scaled_h, scaled_w)
    } else {
        (scaled_w, scaled_h)
    };

    let transform = BitmapTransform::new().map_err(fail)?;
    transform.SetScaledWidth(scaled_w).map_err(fail)?;
    transform.SetScaledHeight(scaled_h).map_err(fail)?;
    transform
        .SetInterpolationMode(BitmapInterpolationMode::Fant)
        .map_err(fail)?;
    let pixels = |color: ColorManagementMode| {
        decoder
            .GetPixelDataTransformedAsync(
                BitmapPixelFormat::Rgba8,
                BitmapAlphaMode::Straight,
                &transform,
                ExifOrientationMode::RespectExifOrientation,
                color,
            )
            .and_then(|op| op.get())
            .and_then(|provider| provider.DetachPixelData())
    };
    // Con perfil de color se pasa a sRGB; si el perfil esta danado, se muestra sin convertir.
    let data = pixels(ColorManagementMode::ColorManageToSRgb)
        .or_else(|_| pixels(ColorManagementMode::DoNotColorManage))
        .map_err(fail)?;
    let expected = out_w as usize * out_h as usize * 4;
    if data.len() != expected {
        return Err(format!(
            "Windows devolvió {} bytes para una imagen de {out_w} x {out_h} px.",
            data.len()
        ));
    }
    Ok(RenderedImage {
        rgba: data.to_vec(),
        width: out_w,
        height: out_h,
    })
}

/// Decodifica una imagen local escalada (sin agrandarla) para caber en `max_w` x `max_h` px.
pub fn decode_image_scaled(path: &Path, max_w: u32, max_h: u32) -> Result<RenderedImage, String> {
    if let Some(reason) = preview_block_reason(path) {
        return Err(reason.to_string());
    }
    let stream = open_read_stream(path)?;
    decode_stream(&stream, max_w, max_h)
}

/// Dibuja la pagina `page_index` (0 = primera) de un PDF local, ajustada a `target_width` px de
/// ancho sin pasar de `max_height` px de alto, sobre fondo blanco.
pub fn render_pdf_page(
    path: &Path,
    page_index: u32,
    target_width: u32,
    max_height: u32,
) -> Result<PdfPageImage, String> {
    if let Some(reason) = preview_block_reason(path) {
        return Err(reason.to_string());
    }
    let stream = open_read_stream(path)?;
    let doc = PdfDocument::LoadFromStreamAsync(&stream)
        .and_then(|op| op.get())
        .map_err(|e| {
            if e.code().0 == HR_WRONG_PASSWORD {
                "El PDF está protegido con contraseña: ábrelo con tu lector de PDF.".to_string()
            } else {
                format!(
                    "No se pudo leer el PDF (¿dañado o incompleto?): {}",
                    short_message(&e)
                )
            }
        })?;
    let page_count = doc.PageCount().map_err(fail)?;
    if page_count == 0 {
        return Err("El PDF no tiene páginas.".to_string());
    }
    let page_index = page_index.min(page_count - 1);
    let page = doc.GetPage(page_index).map_err(fail)?;
    let size = page.Size().map_err(fail)?;
    let (width, height) = fit_page(size.Width, size.Height, target_width, max_height);

    let options = PdfPageRenderOptions::new().map_err(fail)?;
    options.SetDestinationWidth(width).map_err(fail)?;
    options.SetDestinationHeight(height).map_err(fail)?;
    options
        .SetBackgroundColor(Color {
            A: 255,
            R: 255,
            G: 255,
            B: 255,
        })
        .map_err(fail)?;
    let out = InMemoryRandomAccessStream::new().map_err(fail)?;
    page.RenderWithOptionsToStreamAsync(&out, &options)
        .and_then(|op| op.get())
        .map_err(|e| format!("No se pudo dibujar la página: {}", short_message(&e)))?;
    out.Seek(0).map_err(fail)?;
    let out: IRandomAccessStream = out.cast().map_err(fail)?;
    let image = decode_stream(&out, width, height)?;
    Ok(PdfPageImage {
        image,
        page_index,
        page_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// PDF minimo valido: una pagina por `(ancho_pt, alto_pt, contenido)`.
    fn minimal_pdf(pages: &[(u32, u32, &str)]) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        let kids: Vec<String> = (0..pages.len())
            .map(|i| format!("{} 0 R", 3 + 2 * i))
            .collect();
        let mut objects = vec![
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
            format!(
                "2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
                kids.join(" "),
                pages.len()
            ),
        ];
        for (i, (w, h, content)) in pages.iter().enumerate() {
            objects.push(format!(
                "{} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents {} 0 R /Resources << >> >>\nendobj\n",
                3 + 2 * i,
                4 + 2 * i
            ));
            objects.push(format!(
                "{} 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
                4 + 2 * i,
                content.len()
            ));
        }
        for obj in &objects {
            offsets.push(out.len());
            out.extend_from_slice(obj.as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for off in offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    /// BMP de 24 bits sin compresion (filas de abajo hacia arriba, cada una rellena a 4 bytes).
    fn bmp_24(width: u32, rows_top_down: &[Vec<[u8; 3]>]) -> Vec<u8> {
        let height = rows_top_down.len() as u32;
        let row_len = (width * 3).div_ceil(4) * 4;
        let pixels_len = row_len * height;
        let mut out = Vec::new();
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(54 + pixels_len).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(width as i32).to_le_bytes());
        out.extend_from_slice(&(height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&pixels_len.to_le_bytes());
        out.extend_from_slice(&2835u32.to_le_bytes());
        out.extend_from_slice(&2835u32.to_le_bytes());
        out.extend_from_slice(&[0u8; 8]);
        for row in rows_top_down.iter().rev() {
            let mut line = Vec::new();
            for [r, g, b] in row {
                line.extend_from_slice(&[*b, *g, *r]);
            }
            line.resize(row_len as usize, 0);
            out.extend_from_slice(&line);
        }
        out
    }

    fn is_near(px: [u8; 4], rgb: [u8; 3]) -> bool {
        px[3] > 240
            && px[..3]
                .iter()
                .zip(rgb.iter())
                .all(|(a, b)| a.abs_diff(*b) <= 40)
    }

    #[test]
    fn fit_math_never_upscales_and_respects_limits() {
        assert_eq!(fit_scale(400, 200, 200, 200), 0.5);
        assert_eq!(fit_scale(100, 50, 400, 400), 1.0);
        assert_eq!(fit_page(200.0, 100.0, 400, 4000), (400, 200));
        // Pagina muy alta (recibo): se achica para no pasar del alto maximo.
        assert_eq!(fit_page(100.0, 1000.0, 400, 2000), (200, 2000));
        let (w, h) = fit_page(612.0, 792.0, 99_999, 99_999);
        assert!(w <= MAX_OUTPUT_SIDE && h <= MAX_OUTPUT_SIDE);
    }

    #[test]
    fn network_and_missing_paths_are_refused_before_opening() {
        assert!(preview_block_reason(Path::new(r"\\servidor\compartido\a.pdf")).is_some());
        assert!(preview_block_reason(Path::new(r"C:\no\existe\winoptiai-preview.pdf")).is_some());
        assert!(render_pdf_page(Path::new(r"\\servidor\x.pdf"), 0, 400, 400).is_err());
        assert!(decode_image_scaled(Path::new(r"\\servidor\x.png"), 64, 64).is_err());
    }

    #[test]
    fn renders_pdf_pages_upright_with_page_count() {
        let _winrt = WinRtThread::enter();
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("dos-paginas.pdf");
        // Pagina 1: mitad izquierda roja. Pagina 2: cuadro azul abajo a la izquierda.
        let pdf = minimal_pdf(&[
            (200, 100, "1 0 0 rg 0 0 100 100 re f"),
            (200, 100, "0 0 1 rg 0 0 50 50 re f"),
        ]);
        fs::write(&path, pdf).expect("write pdf");

        let first = render_pdf_page(&path, 0, 400, 4000).expect("render page 1");
        assert_eq!(first.page_count, 2);
        assert_eq!(first.page_index, 0);
        assert_eq!((first.image.width, first.image.height), (400, 200));
        assert!(is_near(first.image.pixel(100, 100).unwrap(), [255, 0, 0]));
        assert!(is_near(
            first.image.pixel(300, 100).unwrap(),
            [255, 255, 255]
        ));

        let second = render_pdf_page(&path, 1, 400, 4000).expect("render page 2");
        assert_eq!(second.page_index, 1);
        // El origen del PDF esta abajo: el cuadro azul queda en la mitad inferior de la imagen.
        assert!(is_near(second.image.pixel(50, 150).unwrap(), [0, 0, 255]));
        assert!(is_near(
            second.image.pixel(50, 50).unwrap(),
            [255, 255, 255]
        ));

        // Una pagina fuera de rango se ajusta a la ultima.
        let clamped = render_pdf_page(&path, 9, 200, 4000).expect("render clamped");
        assert_eq!(clamped.page_index, 1);

        // El archivo no queda abierto: se puede mover (como hace la Cuarentena).
        let moved = dir.path().join("movido.pdf");
        fs::rename(&path, &moved).expect("el PDF no debe quedar bloqueado");
    }

    #[test]
    fn broken_pdf_reports_a_clear_error() {
        let _winrt = WinRtThread::enter();
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("roto.pdf");
        fs::write(&path, b"%PDF-1.4\nesto no es un PDF").expect("write");
        let err = render_pdf_page(&path, 0, 300, 300).expect_err("debe fallar");
        assert!(err.contains("PDF"), "{err}");
    }

    #[test]
    fn decodes_images_upright_without_upscaling() {
        let _winrt = WinRtThread::enter();
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("muestra.bmp");
        let red = [255, 0, 0];
        let green = [0, 255, 0];
        let blue = [0, 0, 255];
        let white = [255, 255, 255];
        let black = [0, 0, 0];
        let bmp = bmp_24(4, &[vec![red, green, blue, white], vec![black; 4]]);
        fs::write(&path, bmp).expect("write bmp");

        let img = decode_image_scaled(&path, 100, 100).expect("decode");
        assert_eq!((img.width, img.height), (4, 2), "no se agranda");
        assert!(is_near(img.pixel(0, 0).unwrap(), red));
        assert!(is_near(img.pixel(1, 0).unwrap(), green));
        assert!(is_near(img.pixel(2, 0).unwrap(), blue));
        assert!(is_near(img.pixel(0, 1).unwrap(), black));

        let small = decode_image_scaled(&path, 2, 2).expect("decode scaled");
        assert_eq!((small.width, small.height), (2, 1));

        let text = dir.path().join("no-es-imagen.png");
        fs::write(&text, b"hola").expect("write");
        assert!(decode_image_scaled(&text, 64, 64).is_err());
    }
}
