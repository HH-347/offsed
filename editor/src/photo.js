// Phones save photos the way they were held, with a note on how to turn them that Office
// takes no notice of. Such a photo is turned for good before it goes into a document.

// The note in a JPEG file: 1 is upright, the others are turned or mirrored.
export function orientation(bytes) {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  try {
    if (v.getUint16(0) !== 0xffd8) return 1;
    for (let at = 2; v.getUint8(at) === 0xff && v.getUint8(at + 1) !== 0xda; at += 2 + v.getUint16(at + 2)) {
      if (v.getUint8(at + 1) !== 0xe1 || v.getUint32(at + 4) !== 0x45786966) continue; // "Exif"
      const tiff = at + 10;
      const small = v.getUint16(tiff) === 0x4949;
      const list = tiff + v.getUint32(tiff + 4, small);
      for (let i = 0; i < v.getUint16(list, small); i++) {
        const entry = list + 2 + i * 12;
        if (v.getUint16(entry, small) === 0x112) return v.getUint16(entry + 8, small);
      }
      return 1;
    }
  } catch { /* cut off */ }
  return 1;
}

export async function upright(file) {
  if (file.type !== 'image/jpeg' || orientation(new Uint8Array(await file.arrayBuffer())) === 1) return file;
  try {
    const picture = await createImageBitmap(file, { imageOrientation: 'from-image' });
    const canvas = Object.assign(document.createElement('canvas'), { width: picture.width, height: picture.height });
    canvas.getContext('2d').drawImage(picture, 0, 0);
    const turned = await new Promise((done) => { canvas.toBlob(done, 'image/jpeg', 0.92); });
    return turned ? new File([turned], file.name || '', { type: 'image/jpeg' }) : file;
  } catch { return file; }
}
