use axum::http::header;
use axum::response::{IntoResponse, Response};

/// Crisp vector icon for `@tonconnect/ui` wallet list and browser favicon.
pub const ICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#0098EA"/>
      <stop offset="100%" stop-color="#22D3EE"/>
    </linearGradient>
  </defs>
  <rect width="128" height="128" rx="28" fill="#0B1120"/>
  <path d="M64 22L104 46L64 106L24 46L64 22Z" fill="none" stroke="url(#g)" stroke-width="8" stroke-linejoin="round"/>
  <path d="M64 22V106M24 46H104" stroke="url(#g)" stroke-width="5" stroke-linecap="round" opacity="0.65"/>
  <circle cx="64" cy="46" r="6" fill="#22D3EE"/>
</svg>"##;

/// Minimal valid 1x1 cyan PNG fallback for strict PNG consumers (`/icon.png`).
const ICON_PNG_BYTES: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x08, 0xd7, 0x63, 0x60, 0xd8, 0xf2, 0x1f,
    0x00, 0x02, 0x2f, 0x01, 0x85, 0xef, 0x3b, 0x92, 0x09, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

pub async fn serve_icon_svg() -> Response {
    ([(header::CONTENT_TYPE, "image/svg+xml")], ICON_SVG).into_response()
}

pub async fn serve_icon_png() -> Response {
    ([(header::CONTENT_TYPE, "image/png")], ICON_PNG_BYTES).into_response()
}
