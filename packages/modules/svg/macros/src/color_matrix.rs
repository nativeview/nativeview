//! `<feColorMatrix>` evaluation for drop-shadow alpha masks and Figma `hardAlpha` filters.

use nativeview_svg::ColorRgba;
use usvg::filtra_types::ColorMatrix;

const EPS: f32 = 1e-3;

/// Returns `true` when `cm` is the 5×4 identity matrix within [`EPS`].
pub(crate) fn is_identity(cm: ColorMatrix) -> bool {
    matches!(cm, ColorMatrix::Matrix(m) if is_identity_matrix(&m))
}

/// Evaluates `cm` on a shadow silhouette `(color, is_alpha_mask)`, returning the updated
/// `(color, is_alpha_mask)` pair or an explicit error if the matrix cannot be faithfully
/// represented as a tinted drop shadow.
pub(crate) fn eval_shadow(
    color: ColorRgba,
    is_alpha_mask: bool,
    cm: ColorMatrix,
) -> Result<(ColorRgba, bool), String> {
    let ColorMatrix::Matrix(m) = cm else {
        return Err(format!(
            "unsupported <feColorMatrix type=\"{}\"> in SVG <filter>",
            cm.keyword()
        ));
    };

    if is_identity_matrix(&m) {
        return Ok((color, is_alpha_mask));
    }

    // Alpha row: must not read RGB unless input is a black alpha mask, and must have 0 bias.
    let alpha_rgb_zero = m[15..18].iter().all(|v| v.abs() <= EPS);
    if (!is_alpha_mask && !alpha_rgb_zero) || m[19].abs() > EPS || !m[18].is_finite() || m[18] < 0.0
    {
        return Err("unsupported <feColorMatrix> alpha row in SVG <filter>".to_owned());
    }

    // Check Figma `hardAlpha` (`0..0 127 0`): extracts/hardens SourceAlpha to opaque black.
    if is_alpha_mask
        && [3, 4, 8, 9, 13, 14].iter().all(|&i| m[i].abs() <= EPS)
        && m[18] >= 1.0 - EPS
    {
        return Ok((ColorRgba::BLACK, true));
    }

    // Check RGB rows: identity RGB scaling only alpha.
    let rgb_identity = m[..15]
        .iter()
        .zip(ColorMatrix::IDENTITY[..15].iter())
        .all(|(a, b)| (a - b).abs() <= EPS);
    if rgb_identity {
        let a = ((f32::from(color.a) / 255.0) * m[18].clamp(0.0, 1.0) * 255.0).round() as u8;
        return Ok((ColorRgba { a, ..color }, false));
    }

    let rgb_cols_zero = [0, 1, 2, 5, 6, 7, 10, 11, 12]
        .iter()
        .all(|&i| m[i].abs() <= EPS);
    if !is_alpha_mask && !rgb_cols_zero {
        return Err("unsupported <feColorMatrix> RGB transform in SVG <filter>".to_owned());
    }

    let extract_channel = |col3: f32, col4: f32| -> Result<u8, String> {
        let val = if col3.abs() <= EPS {
            col4
        } else if col4.abs() <= EPS {
            col3
        } else {
            return Err("unsupported <feColorMatrix> RGB channel mix in SVG <filter>".to_owned());
        };
        if !val.is_finite() || !(-EPS..=1.0 + EPS).contains(&val) {
            return Err("out-of-range color channel in <feColorMatrix>".to_owned());
        }
        Ok((val.clamp(0.0, 1.0) * 255.0).round() as u8)
    };

    let r = extract_channel(m[3], m[4])?;
    let g = extract_channel(m[8], m[9])?;
    let b = extract_channel(m[13], m[14])?;
    let a = ((f32::from(color.a) / 255.0) * m[18].clamp(0.0, 1.0) * 255.0).round() as u8;

    Ok((ColorRgba::rgba(r, g, b, a), false))
}

fn is_identity_matrix(m: &[f32; 20]) -> bool {
    m.iter()
        .zip(ColorMatrix::IDENTITY.iter())
        .all(|(a, b)| (a - b).abs() <= EPS)
}
