//! Measure exterior white space in the rendered CropBox, then edit only the page boxes.

use pdfcraft_render::{PageInfo, PageRenderer, RenderConfig, RenderRequest, effective_scale, pixel_bounds};

use crate::{Document, Edit, EditError, guard};

impl Document {
    /// Prepare one undoable CropBox edit for these zero-based pages of the current revision.
    /// Blank pages and pages whose visible bounds already fill the CropBox need no edit.
    pub fn white_margin_crop_edit(&self, pages: &[usize]) -> Result<Option<Edit>, EditError> {
        if !self.editable() {
            return Err(EditError::ReadOnly(self.read_only_reason.clone().unwrap_or_default()));
        }
        if !self.allows_assembly() {
            return Err(EditError::NotPermitted("page changes"));
        }
        let mut pages = pages.to_vec();
        pages.sort_unstable();
        pages.dedup();
        if let Some(&last) = pages.last()
            && last >= self.info.pages.len()
        {
            return Err(pdfcraft_organize::OrganizeError::NoSuchPage(last).into());
        }
        guard(|| {
            // Use the PDF's own appearance and default layer state, independent of reading
            // colours and temporarily hidden comments or layers in the viewer.
            let config = RenderConfig { password: self.config.password.clone(), reject_oversize: true, ..Default::default() };
            let mut renderer = PageRenderer::new(self.display.clone(), config);
            let mut boxes = Vec::new();
            for page in pages {
                let Some(info) = self.info.pages.get(page) else { return Err(pdfcraft_organize::OrganizeError::NoSuchPage(page).into()) };
                if let Some(rect) = content_box(&mut renderer, page, info)? {
                    boxes.push((page, rect));
                }
            }
            Ok((!boxes.is_empty()).then_some(Edit::CropWhiteMargins { boxes }))
        })
        .map_err(|e| EditError::Invalid(format!("couldn't measure white margins: {e}")))?
    }
}

fn content_box(renderer: &mut PageRenderer, page: usize, info: &PageInfo) -> Result<Option<[f64; 4]>, EditError> {
    let (w, h) = (info.width, info.height);
    let [x0, y0, x1, y1] = info.crop;
    if ![w, h, x0, y0, x1, y1].iter().all(|v| v.is_finite()) || w < 1.0 || h < 1.0 || x1 - x0 < 1.0 || y1 - y0 < 1.0 {
        return Ok(None);
    }
    // Resolve thin marks at up to 288 dpi, with one bounded raster in memory at a time.
    let scale = effective_scale(w, h, 4.0_f32.min((8_000_000.0 / w / h).sqrt()));
    let raster = renderer.render(RenderRequest { page, scale, ..Default::default() });
    let fail = |e: &str| EditError::Invalid(format!("couldn't measure white margins on page {}: {e}", page + 1));
    if let Some(e) = raster.error {
        return Err(fail(&e));
    }
    if !raster.warnings.is_empty() {
        return Err(fail("the page could not be rendered faithfully"));
    }

    let (width, height) = (raster.width as usize, raster.height as usize);
    // A single non-white pixel counts, even when faint or disconnected from other artwork.
    let Some([left, top, right, bottom]) = pixel_bounds(width, height, &raster.rgba, |p| *p != [255; 4]) else {
        return Ok(None);
    };
    // Include the entire pixel and retain at least half a displayed point around the detected bounds.
    let pad = (scale * 0.5).ceil().max(1.0) as usize;
    let [left, top, right, bottom] = [left.saturating_sub(pad), top.saturating_sub(pad), right.saturating_add(pad), bottom.saturating_add(pad)];
    let point = |edge: usize, side: usize, length: f32| if edge >= side { length } else { (edge as f32 / scale).min(length) };
    let [a, b] = info.view_to_user(point(left, width, w), point(top, height, h));
    let [c, d] = info.view_to_user(point(right, width, w), point(bottom, height, h));
    let rect = [a.min(c).max(x0), b.min(d).max(y0), a.max(c).min(x1), b.max(d).min(y1)];
    // The page-box editor requires one unit per side. Very small existing pages are left alone.
    if rect == info.crop || rect[2] - rect[0] < 1.0 || rect[3] - rect[1] < 1.0 {
        return Ok(None);
    }
    Ok(Some(rect.map(f64::from)))
}
