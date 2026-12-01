//! ImageVeil core.
//!
//! 两条腿：
//!  1. 可逆像素置换（Hilbert / Morton 空间填充曲线、方块重排、全局像素打乱、组合）
//!  2. 可选流加密（PBKDF2-SHA256 派生密钥 + SHA256-CTR 密钥流）
//!
//! 产物是**合法 PNG**：任何看图软件都能打开，但看到的是一团乱码。
//! 参数写在 PNG 的 tEXt chunk（keyword = "veil"）里。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const KEYWORD: &str = "veil";
pub const PBKDF2_ITERS: u32 = 100_000;
pub const MAX_PIXELS: usize = 40_000_000;

// ---------------------------------------------------------------- hex

pub fn to_hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push_str(&format!("{:02x}", x));
    }
    s
}

pub fn from_hex(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 {
        return Err("十六进制长度非法".into());
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(s.len() / 2);
    for i in (0..bytes.len()).step_by(2) {
        let hi = hexval(bytes[i])?;
        let lo = hexval(bytes[i + 1])?;
        out.push(hi * 16 + lo);
    }
    Ok(out)
}

fn hexval(c: u8) -> Result<u8, String> {
    match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        b'A'..=b'F' => Ok(c - b'A' + 10),
        _ => Err("十六进制内容非法".into()),
    }
}

// ---------------------------------------------------------------- PRNG

/// 由 seed 决定的确定性字节流：block j = SHA256(seed || be64(j))。
pub struct Prng {
    seed: Vec<u8>,
    buf: [u8; 32],
    pos: usize,
    ctr: u64,
}

impl Prng {
    pub fn new(seed: &[u8]) -> Self {
        Prng { seed: seed.to_vec(), buf: [0u8; 32], pos: 32, ctr: 0 }
    }

    fn refill(&mut self) {
        let mut h = Sha256::new();
        h.update(&self.seed);
        h.update(self.ctr.to_be_bytes());
        self.buf.copy_from_slice(&h.finalize());
        self.ctr += 1;
        self.pos = 0;
    }

    fn byte(&mut self) -> u8 {
        if self.pos >= 32 {
            self.refill();
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        b
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut v = 0u64;
        for _ in 0..8 {
            v = (v << 8) | self.byte() as u64;
        }
        v
    }

    /// 无偏的 [0, n) 随机数（拒绝采样）。
    pub fn next_below(&mut self, n: u64) -> u64 {
        if n <= 1 {
            return 0;
        }
        let rem = ((1u128 << 64) % n as u128) as u64;
        if rem == 0 {
            return self.next_u64() % n;
        }
        let limit = u64::MAX - rem; // 可接受 [0, limit]，共 2^64 - rem 个数
        loop {
            let u = self.next_u64();
            if u <= limit {
                return u % n;
            }
        }
    }
}

// ---------------------------------------------------------------- curves

fn rot_step(n: usize, x: &mut usize, y: &mut usize, rx: usize, ry: usize) {
    if ry == 0 {
        if rx == 1 {
            *x = n - 1 - *x;
            *y = n - 1 - *y;
        }
        std::mem::swap(x, y);
    }
}

fn hilbert_d2xy(n: usize, mut d: usize) -> (usize, usize) {
    let mut x = 0usize;
    let mut y = 0usize;
    let mut s = 1usize;
    while s < n {
        let rx = (d >> 1) & 1;
        let ry = (d ^ rx) & 1;
        rot_step(s, &mut x, &mut y, rx, ry);
        x += s * rx;
        y += s * ry;
        d >>= 2;
        s <<= 1;
    }
    (x, y)
}

fn morton_d2xy(n: usize, d: usize) -> (usize, usize) {
    let mut x = 0usize;
    let mut y = 0usize;
    let mut i = 0usize;
    let mut s = 1usize;
    while s < n {
        if d & (1 << (2 * i)) != 0 {
            x |= 1 << i;
        }
        if d & (1 << (2 * i + 1)) != 0 {
            y |= 1 << i;
        }
        i += 1;
        s <<= 1;
    }
    (x, y)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Curve {
    Hilbert,
    Morton,
}

// ---------------------------------------------------------------- plan

pub struct BlockPlan {
    w: usize,
    h: usize,
    b: usize,
    bx: usize,
    by: usize,
    target: Vec<u32>,
    inv: Vec<u32>,
    rot: Vec<u8>,
    flip: Vec<u8>,
}

impl BlockPlan {
    fn build(prng: &mut Prng, w: usize, h: usize, b: usize) -> BlockPlan {
        let bx = (w + b - 1) / b;
        let by = (h + b - 1) / b;
        let nb = bx * by;
        let mut target: Vec<u32> = (0..nb as u32).collect();
        let mut rot = vec![0u8; nb];
        let mut flip = vec![0u8; nb];

        // 按块尺寸分组（key = (bh, bw)），组按 key 升序处理 —— 保证确定性
        let mut groups: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
        for r in 0..by {
            for c in 0..bx {
                let id = r * bx + c;
                let bw = b.min(w - c * b);
                let bh = b.min(h - r * b);
                groups.entry((bh, bw)).or_default().push(id);
            }
        }

        for ((bh, bw), members) in groups.iter() {
            let m = members.len();
            let mut order: Vec<usize> = (0..m).collect();
            for i in (1..m).rev() {
                let j = prng.next_below(i as u64 + 1) as usize;
                order.swap(i, j);
            }
            for i in 0..m {
                target[members[i]] = members[order[i]] as u32;
            }
            for i in 0..m {
                let id = members[i];
                rot[id] = if bw == bh {
                    prng.next_below(4) as u8
                } else {
                    (2 * prng.next_below(2)) as u8
                };
            }
            for i in 0..m {
                flip[members[i]] = prng.next_below(2) as u8;
            }
        }

        let mut inv = vec![0u32; nb];
        for (i, t) in target.iter().enumerate() {
            inv[*t as usize] = i as u32;
        }

        BlockPlan { w, h, b, bx, by, target, inv, rot, flip }
    }

    fn forward(&self, src: &[u8], dst: &mut [u8]) {
        let (w, b, bx, by) = (self.w, self.b, self.bx, self.by);
        for r in 0..by {
            for c in 0..bx {
                let id = r * bx + c;
                let bw = b.min(w - c * b);
                let bh = b.min(self.h - r * b);
                let tid = self.target[id] as usize;
                let tc = tid % bx;
                let tr = tid / bx;
                let rot = self.rot[id] as usize;
                let flip = self.flip[id];
                for v in 0..bh {
                    for u in 0..bw {
                        let mut uu = u;
                        let mut vv = v;
                        if flip == 1 {
                            uu = bw - 1 - uu;
                        }
                        match rot {
                            1 => {
                                let (a, bb) = (vv, bh - 1 - uu);
                                uu = a;
                                vv = bb;
                            }
                            2 => {
                                uu = bw - 1 - uu;
                                vv = bh - 1 - vv;
                            }
                            3 => {
                                let (a, bb) = (bw - 1 - vv, uu);
                                uu = a;
                                vv = bb;
                            }
                            _ => {}
                        }
                        let si = ((r * b + v) * w + (c * b + u)) * 4;
                        let di = ((tr * b + vv) * w + (tc * b + uu)) * 4;
                        dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
                    }
                }
            }
        }
    }

    fn inverse(&self, src: &[u8], dst: &mut [u8]) {
        let (w, b, bx, by) = (self.w, self.b, self.bx, self.by);
        for tr in 0..by {
            for tc in 0..bx {
                let tid = tr * bx + tc;
                let id = self.inv[tid] as usize;
                let bw = b.min(w - (id % bx) * b);
                let bh = b.min(self.h - (id / bx) * b);
                let rot = self.rot[id] as usize;
                let flip = self.flip[id];
                for vv in 0..bh {
                    for uu in 0..bw {
                        let mut u = uu;
                        let mut v = vv;
                        match rot {
                            1 => {
                                u = bh - 1 - vv;
                                v = uu;
                            }
                            2 => {
                                u = bw - 1 - uu;
                                v = bh - 1 - vv;
                            }
                            3 => {
                                u = vv;
                                v = bw - 1 - uu;
                            }
                            _ => {}
                        }
                        if flip == 1 {
                            u = bw - 1 - u;
                        }
                        let si = ((tr * b + vv) * w + (tc * b + uu)) * 4;
                        let di = (((id / bx) * b + v) * w + ((id % bx) * b + u)) * 4;
                        dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
                    }
                }
            }
        }
    }
}

pub enum Op {
    Perm(Vec<u32>),
    Block(BlockPlan),
}

impl Op {
    fn forward(&self, src: &[u8], dst: &mut [u8]) {
        match self {
            Op::Perm(seq) => {
                for (i, t) in seq.iter().enumerate() {
                    let d = *t as usize * 4;
                    let s = i * 4;
                    dst[d..d + 4].copy_from_slice(&src[s..s + 4]);
                }
            }
            Op::Block(p) => p.forward(src, dst),
        }
    }

    fn inverse(&self, src: &[u8], dst: &mut [u8]) {
        match self {
            Op::Perm(seq) => {
                for (i, s) in seq.iter().enumerate() {
                    let si = *s as usize * 4;
                    let di = i * 4;
                    dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
                }
            }
            Op::Block(p) => p.inverse(src, dst),
        }
    }
}

pub struct Plan {
    pub ops: Vec<Op>,
}

pub fn normalize_mode(mode: &str) -> Result<String, String> {
    let m = mode.trim().to_ascii_lowercase();
    match m.as_str() {
        "hilbert" | "morton" | "block" | "pixel" | "combo" => Ok(m),
        "" => Ok("combo".into()),
        other => Err(format!("未知的混淆方式：{}", other)),
    }
}

fn perm_pixel(prng: &mut Prng, n: usize) -> Vec<u32> {
    let mut seq: Vec<u32> = (0..n as u32).collect();
    for i in (1..n).rev() {
        let j = prng.next_below(i as u64 + 1) as usize;
        seq.swap(i, j);
    }
    seq
}

fn perm_curve(w: usize, h: usize, kind: Curve) -> Vec<u32> {
    let n = w * h;
    let mut seq = vec![0u32; n];
    let s = w.max(h).max(1).next_power_of_two();
    let mut k = 0usize;
    for d in 0..(s * s) {
        let (x, y) = match kind {
            Curve::Hilbert => hilbert_d2xy(s, d),
            Curve::Morton => morton_d2xy(s, d),
        };
        if x < w && y < h {
            seq[y * w + x] = k as u32;
            k += 1;
        }
    }
    debug_assert_eq!(k, n, "曲线覆盖像素数必须等于 n");
    seq
}

pub fn build_plan(mode: &str, w: usize, h: usize, block: usize, seed: &[u8]) -> Plan {
    let mut prng = Prng::new(seed);
    let mut ops: Vec<Op> = Vec::new();
    let b = block.clamp(2, 256);
    match mode {
        "pixel" => ops.push(Op::Perm(perm_pixel(&mut prng, w * h))),
        "hilbert" => ops.push(Op::Perm(perm_curve(w, h, Curve::Hilbert))),
        "morton" => ops.push(Op::Perm(perm_curve(w, h, Curve::Morton))),
        "block" => ops.push(Op::Block(BlockPlan::build(&mut prng, w, h, b))),
        _ => {
            ops.push(Op::Block(BlockPlan::build(&mut prng, w, h, b)));
            ops.push(Op::Perm(perm_pixel(&mut prng, w * h)));
        }
    }
    Plan { ops }
}

// ---------------------------------------------------------------- crypto

pub fn derive_key(password: &str, salt: &[u8]) -> [u8; 32] {
    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, PBKDF2_ITERS, &mut key);
    key
}

pub fn keystream(key: &[u8; 32], nonce: &[u8], len: usize, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(len);
    let mut i: u64 = 0;
    while out.len() < len {
        let mut h = Sha256::new();
        h.update(key);
        h.update(nonce);
        h.update(i.to_be_bytes());
        out.extend_from_slice(&h.finalize());
        i += 1;
    }
    out.truncate(len);
}

/// 只加密 RGB 三通道，跳过 alpha。
/// 理由：alpha 也参与 XOR 的话，产物 PNG 会变成半透明噪声，
/// 寻常看图软件的白底上几乎看不见东西——反而削弱了"打开就是乱码"的效果。
pub fn xor_in_place(data: &mut [u8], key: &[u8; 32], nonce: &[u8]) {
    let mut ks = Vec::new();
    keystream(key, nonce, data.len(), &mut ks);
    for (i, a) in data.iter_mut().enumerate() {
        if i % 4 != 3 {
            *a ^= ks[i];
        }
    }
}

fn chk_of(plain: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(&plain[..plain.len().min(8)]);
    let d = h.finalize();
    to_hex(&d[..8])
}

pub fn rand_bytes(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    if getrandom::getrandom(&mut v).is_err() {
        // 退化路径：用时间 + 地址混一点熵（几乎不会走到）
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E3779B97F4A7C15);
        let mut h = Sha256::new();
        h.update(t.to_be_bytes());
        h.update(format!("{:p}", &v).as_bytes());
        let d = h.finalize();
        for i in 0..n {
            v[i] = d[i % 32];
        }
    }
    v
}

// ---------------------------------------------------------------- meta

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Meta {
    pub v: u32,
    pub w: u32,
    pub h: u32,
    pub mode: String,
    pub block: u32,
    pub seed: String,
    pub enc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iters: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chk: Option<String>,
}

// ---------------------------------------------------------------- png

pub struct Decoded {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    pub meta: Option<String>,
}

fn to_rgba(raw: Vec<u8>, n: usize, ct: png::ColorType) -> Vec<u8> {
    match ct {
        png::ColorType::Rgba => raw,
        png::ColorType::Rgb => {
            let mut o = Vec::with_capacity(n * 4);
            for i in 0..n {
                o.extend_from_slice(&raw[i * 3..i * 3 + 3]);
                o.push(255);
            }
            o
        }
        png::ColorType::Grayscale => {
            let mut o = vec![0u8; n * 4];
            for i in 0..n {
                let g = raw[i];
                o[i * 4] = g;
                o[i * 4 + 1] = g;
                o[i * 4 + 2] = g;
                o[i * 4 + 3] = 255;
            }
            o
        }
        png::ColorType::GrayscaleAlpha => {
            let mut o = vec![0u8; n * 4];
            for i in 0..n {
                let g = raw[i * 2];
                o[i * 4] = g;
                o[i * 4 + 1] = g;
                o[i * 4 + 2] = g;
                o[i * 4 + 3] = raw[i * 2 + 1];
            }
            o
        }
        png::ColorType::Indexed => {
            let mut o = Vec::with_capacity(n * 4);
            for i in 0..n {
                o.extend_from_slice(&[raw[i], raw[i], raw[i], 255]);
            }
            o
        }
    }
}

pub fn decode_png(bytes: &[u8]) -> Result<Decoded, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| format!("PNG 解析失败：{e}"))?;
    let meta = {
        let info = reader.info();
        info.uncompressed_latin1_text
            .iter()
            .find(|t| t.keyword == KEYWORD)
            .map(|t| t.text.clone())
    };
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).map_err(|e| format!("PNG 解码失败：{e}"))?;
    let w = frame.width as usize;
    let h = frame.height as usize;
    if w == 0 || h == 0 || w * h > MAX_PIXELS {
        return Err("图片尺寸不支持（过大或为空）".into());
    }
    buf.truncate(frame.buffer_size());
    let rgba = to_rgba(buf, w * h, frame.color_type);
    Ok(Decoded { w, h, rgba, meta })
}

pub fn encode_png(w: usize, h: usize, rgba: &[u8], meta: Option<&str>) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::new();
    let opaque = rgba.chunks_exact(4).all(|p| p[3] == 255);
    {
        let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
        enc.set_color(if opaque { png::ColorType::Rgb } else { png::ColorType::Rgba });
        enc.set_depth(png::BitDepth::Eight);
        if let Some(m) = meta {
            enc.add_text_chunk(KEYWORD.to_string(), m.to_string())
                .map_err(|e| format!("写入元数据失败：{e}"))?;
        }
        let mut writer = enc.write_header().map_err(|e| format!("PNG 编码失败：{e}"))?;
        if opaque {
            let mut rgb = Vec::with_capacity(w * h * 3);
            for p in rgba.chunks_exact(4) {
                rgb.extend_from_slice(&p[..3]);
            }
            writer.write_image_data(&rgb).map_err(|e| format!("PNG 写入失败：{e}"))?;
        } else {
            writer.write_image_data(rgba).map_err(|e| format!("PNG 写入失败：{e}"))?;
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- seal / reveal

pub struct SealOut {
    pub png: Vec<u8>,
    pub meta: Meta,
}

pub fn load_any_image(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let img = image::load_from_memory(bytes).map_err(|_| "无法识别的图片格式（支持 JPG/PNG/WebP/BMP/GIF）".to_string())?;
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w == 0 || h == 0 {
        return Err("图片尺寸为空".into());
    }
    if w * h > MAX_PIXELS {
        return Err(format!("图片太大（{}×{}），上限约 4000 万像素", w, h));
    }
    Ok((w, h, img.to_rgba8().into_raw()))
}

pub fn seal(
    bytes: &[u8],
    mode: &str,
    block: u32,
    password: &str,
    seed_hex: Option<&str>,
) -> Result<SealOut, String> {
    let mode = normalize_mode(mode)?;
    let (w, h, mut px) = load_any_image(bytes)?;
    let seed = match seed_hex {
        Some(s) if !s.is_empty() => {
            let s = from_hex(s)?;
            if s.len() != 16 {
                return Err("seed 必须是 32 位十六进制".into());
            }
            s
        }
        _ => rand_bytes(16),
    };
    let plan = build_plan(&mode, w, h, block as usize, &seed);

    let mut next = vec![0u8; px.len()];
    for op in &plan.ops {
        op.forward(&px, &mut next);
        std::mem::swap(&mut px, &mut next);
    }

    let mut meta = Meta {
        v: 1,
        w: w as u32,
        h: h as u32,
        mode: mode.clone(),
        block: block.clamp(2, 256),
        seed: to_hex(&seed),
        enc: "none".into(),
        salt: None,
        iters: None,
        nonce: None,
        chk: None,
    };

    if !password.is_empty() {
        let salt = rand_bytes(16);
        let nonce = rand_bytes(8);
        let chk = chk_of(&px);
        let key = derive_key(password, &salt);
        xor_in_place(&mut px, &key, &nonce);
        meta.enc = "sctr".into();
        meta.salt = Some(to_hex(&salt));
        meta.iters = Some(PBKDF2_ITERS);
        meta.nonce = Some(to_hex(&nonce));
        meta.chk = Some(chk);
    }

    let json = serde_json::to_string(&meta).map_err(|e| format!("元数据序列化失败：{e}"))?;
    let png = encode_png(w, h, &px, Some(&json))?;
    Ok(SealOut { png, meta })
}

pub fn reveal(bytes: &[u8], password: &str) -> Result<(Vec<u8>, Meta), String> {
    let dec = decode_png(bytes)?;
    let json = match dec.meta {
        Some(j) => j,
        None => return Err("这不是 ImageVeil 混淆图".into()),
    };
    let meta: Meta = serde_json::from_str(&json).map_err(|_| "混淆图的元数据已损坏".to_string())?;
    if meta.v != 1 {
        return Err(format!("不支持的格式版本：{}", meta.v));
    }
    if meta.w as usize != dec.w || meta.h as usize != dec.h {
        return Err("文件尺寸与元数据不符，可能被修改过".into());
    }
    let mode = normalize_mode(&meta.mode)?;
    let seed = from_hex(&meta.seed)?;
    let mut px = dec.rgba;

    if meta.enc == "sctr" {
        if password.is_empty() {
            return Err(String::from("这张图加了密码，请输入密码"));
        }
        let salt = from_hex(meta.salt.as_deref().unwrap_or(""))?;
        let nonce = from_hex(meta.nonce.as_deref().unwrap_or(""))?;
        if nonce.len() != 8 || salt.is_empty() {
            return Err("混淆图的密钥参数已损坏".into());
        }
        let key = derive_key(password, &salt);
        xor_in_place(&mut px, &key, &nonce);
        let expect = meta.chk.clone().unwrap_or_default();
        if !expect.is_empty() && chk_of(&px) != expect {
            return Err("密码不正确".into());
        }
    } else if meta.enc != "none" {
        return Err(format!("不支持的加密方式：{}", meta.enc));
    }

    let plan = build_plan(&mode, dec.w, dec.h, meta.block as usize, &seed);
    let mut next = vec![0u8; px.len()];
    for op in plan.ops.iter().rev() {
        op.inverse(&px, &mut next);
        std::mem::swap(&mut px, &mut next);
    }

    let png = encode_png(dec.w, dec.h, &px, None)?;
    Ok((png, meta))
}

/// 生成缩略预览（长边 <= max）。
pub fn thumbnail_png(png_bytes: &[u8], max: u32) -> Result<Vec<u8>, String> {    let img = image::load_from_memory(png_bytes).map_err(|e| format!("预览生成失败：{e}"))?;
    let (w, h) = (img.width(), img.height());
    let scale = (max as f32 / w.max(h) as f32).min(1.0);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let small = img.resize_exact(nw, nh, image::imageops::FilterType::Triangle).to_rgba8();
    encode_png(nw as usize, nh as usize, &small.into_raw(), None)
}

/// 预览用：把图片缩到长边 <= max，返回 PNG 字节。
/// 调参预览不该为了一张缩略图把 4K 图整张置乱一遍。
pub fn shrink_png(bytes: &[u8], max: u32) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(bytes)
        .map_err(|_| String::from("无法识别的图片格式（支持 JPG/PNG/WebP/BMP/GIF）"))?;
    let (w, h) = (img.width(), img.height());
    if w.max(h) <= max {
        return Ok(bytes.to_vec());
    }
    let scale = max as f32 / w.max(h) as f32;
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let small = img
        .resize_exact(nw, nh, image::imageops::FilterType::Triangle)
        .to_rgba8();
    encode_png(nw as usize, nh as usize, &small.into_raw(), None)
}

/// 只读 PNG 头部拿 eil 元数据，不解像素——列表里快速判断"是不是混淆图"。
pub fn peek_meta(bytes: &[u8]) -> Option<Meta> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let reader = decoder.read_info().ok()?;
    let info = reader.info();
    let text = info
        .uncompressed_latin1_text
        .iter()
        .find(|t| t.keyword == KEYWORD)?
        .text
        .clone();
    serde_json::from_str::<Meta>(&text).ok()
}
