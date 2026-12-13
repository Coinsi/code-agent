"""Optional stdin/stdout integration example for CodeAgent.
Dependencies: reportlab for PDF output and pypdf for text extraction.
Run with a trusted isolated Python installation. Does not render active content.
"""
import io,sys

LIMIT=16<<20
def to_pdf(raw):
    from reportlab.pdfgen import canvas
    from reportlab.pdfbase import pdfmetrics
    from reportlab.pdfbase.cidfonts import UnicodeCIDFont
    doc=io.BytesIO()
    pdf=canvas.Canvas(doc,pagesize=(595,842),pageCompression=1)
    pdfmetrics.registerFont(UnicodeCIDFont("STSong-Light"))
    y=796
    pages=1
    for line in raw.decode("utf-8-sig").expandtabs(4).splitlines():
        while True:
            chunk=""
            width=0
            for ch in line[:150]:
                advance=pdfmetrics.stringWidth(ch,"STSong-Light",11)
                if width+advance>508:break
                width+=advance
                chunk+=ch
            line=line[len(chunk):]
            if y<44:
                pages+=1
                if pages>200:raise ValueError("document exceeds page limit")
                pdf.showPage();y=796
            pdf.setFont("STSong-Light",11)
            pdf.drawString(43,y,chunk)
            y-=16
            if not line:break
    pdf.save()
    return doc.getvalue()

def extract(raw):
    from pypdf import PdfReader
    pdf=PdfReader(io.BytesIO(raw),strict=True)
    if pdf.is_encrypted or len(pdf.pages)>200:
        raise ValueError("encrypted or oversized document")
    text=bytearray()
    for page in pdf.pages:
        text.extend((page.extract_text() or "").encode("utf8"))
        if len(text)>LIMIT:raise ValueError("text output too large")
        text.extend(b"\n")
    if not text.strip():raise ValueError("no embedded text. OCR is required")
    return bytes(text)

if __name__=="__main__":
    if len(sys.argv)==3:
        # Optional explicit operator-owned site-packages for isolated Python.
        from pathlib import Path
        packages=Path(sys.argv[2])
        if not packages.is_absolute() or not packages.is_dir():raise ValueError("unavailable package directory")
        sys.path.append(str(packages))
    source=sys.stdin.buffer.read(LIMIT+1)
    if not source or len(source)>LIMIT:raise ValueError("empty or oversized input")
    result={"pdf":to_pdf,"extract":extract}[sys.argv[1]](source)
    if len(result)>LIMIT:raise ValueError("result too large")
    sys.stdout.buffer.write(result)
