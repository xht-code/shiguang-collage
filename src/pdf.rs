fn push_obj(out: &mut Vec<u8>, offsets: &mut Vec<usize>, body: &[u8]) {
    offsets.push(out.len());
    out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(b"endobj\n");
}

pub fn single_image_pdf(jpeg: &[u8], px_w: u32, px_h: u32, page_w: f32, page_h: f32) -> Vec<u8> {
    let content = format!("q {:.4} 0 0 {:.4} 0 0 cm /Im0 Do Q\n", page_w, page_h);
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.4} {:.4}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>\n",
        page_w, page_h
    );
    let image_dict = format!(
        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\n",
        px_w,
        px_h,
        jpeg.len()
    );
    let content_dict = format!("<< /Length {} >>\n", content.len());

    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets: Vec<usize> = Vec::new();

    push_obj(&mut out, &mut offsets, b"<< /Type /Catalog /Pages 2 0 R >>\n");
    push_obj(
        &mut out,
        &mut offsets,
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>\n",
    );
    push_obj(&mut out, &mut offsets, page.as_bytes());

    let mut image = Vec::with_capacity(image_dict.len() + jpeg.len() + 20);
    image.extend_from_slice(image_dict.as_bytes());
    image.extend_from_slice(b"stream\n");
    image.extend_from_slice(jpeg);
    image.extend_from_slice(b"\nendstream\n");
    push_obj(&mut out, &mut offsets, &image);

    let mut stream = Vec::with_capacity(content_dict.len() + content.len() + 20);
    stream.extend_from_slice(content_dict.as_bytes());
    stream.extend_from_slice(b"stream\n");
    stream.extend_from_slice(content.as_bytes());
    stream.extend_from_slice(b"endstream\n");
    push_obj(&mut out, &mut offsets, &stream);

    let xref_at = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", offsets.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for &off in &offsets {
        out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            offsets.len() + 1,
            xref_at
        )
        .as_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_single_page_pdf() {
        let jpeg = vec![0xff, 0xd8, 0x01, 0x02, 0xff, 0xd9];
        let pdf = single_image_pdf(&jpeg, 10, 20, 100.0, 200.0);
        assert!(pdf.starts_with(b"%PDF-1.4\n"));

        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/MediaBox [0 0 100.0000 200.0000]"));
        assert!(text.contains("/Filter /DCTDecode /Length 6 >>"));

        let startxref = text
            .rsplit("startxref\n")
            .next()
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert_eq!(&pdf[startxref..startxref + 4], b"xref");

        let xref_text = String::from_utf8_lossy(&pdf[startxref..]);
        let mut lines = xref_text.lines();
        assert_eq!(lines.next(), Some("xref"));
        assert_eq!(lines.next(), Some("0 6"));
        assert_eq!(lines.next(), Some("0000000000 65535 f "));
        for object in 1..=5 {
            let entry = lines.next().unwrap();
            let offset = entry[..10].parse::<usize>().unwrap();
            let expected = format!("{object} 0 obj\n");
            assert!(
                pdf[offset..].starts_with(expected.as_bytes()),
                "object {object} offset points to the wrong entry"
            );
        }
    }
}
