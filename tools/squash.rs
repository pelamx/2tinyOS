use std::env; use std::fs;
const K: u64 = 0xffffffff9E3779B1u64;

fn flat(e:&[u8])->Vec<u8>{ if e.len()<4 || &e[..4]!=b"\x7fELF"{return e.to_vec()} let g=|o:usize,n:usize|(0..n).rev().fold(0usize,|a,i|a<<8|e[o+i] as usize);
 let (ph,sz,n)=(g(32,8),g(54,2),g(56,2)); let mut out:Vec<u8>=vec![]; let mut base=0usize;
 for i in 0..n{let p=ph+i*sz; if g(p,4)!=1{continue} let (o,v,f)=(g(p+8,8),g(p+16,8),g(p+32,8)); if f==0{continue} if out.is_empty(){base=v} if v<base{continue} out.resize(v-base,0); out.extend(&e[o..o+f]);} out}

// Ortak model. Masks (maske, agirlik); base; boost.
struct Model{ t:Vec<u8>, m:Vec<(u8,u32)>, base:u64, boost:u32 }
impl Model{
 fn new()->Self{ Model{ t:vec![0u8;1<<20], m:vec![(0,0),(17,0),(3,1),(2,1),(4,1),(8,0),(10,1)], base:3, boost:1 } }
 // buf: 8 bayt sifir + veri. pos: buf icindeki konum. ctx: byte-ici durum.
 fn predict(&self, buf:&[u8], pos:usize, ctx:u64, slots:&mut [usize;16])->u32{
   let mut n=[self.base;2];
   for (i,&(m,w)) in self.m.iter().enumerate(){
     let mut h=((m as u64)<<10)+ctx; let mut mm=m; let mut p=pos;
     loop{ p-=1; h=h.wrapping_add(buf[p] as u64*(mm as u64&1)).wrapping_mul(K); mm>>=1; if mm==0{break} }
     let s=((h<<20>>45)<<1) as usize; slots[i]=s;
     let (a,z)=(self.t[s] as u64,self.t[s+1] as u64);
     let ww=w+if a==0||z==0{self.boost}else{0}; n[0]+=a<<ww; n[1]+=z<<ww;
   }
   // p0 = P(bit==0), 12-bit
   ((n[0]*4096/(n[0]+n[1])).max(1).min(4095)) as u32
 }
 fn update(&mut self, slots:&[usize;16], bit:usize){
   for i in 0..self.m.len(){ let s=slots[i]; self.t[s+bit]=self.t[s+bit].wrapping_add(1);
     let o=s+1-bit; self.t[o]=(self.t[o]+1)/2; }
 }
}

struct Enc{ low:u64, range:u32, out:Vec<u8> }
impl Enc{ fn new()->Self{Enc{low:0,range:0xFFFFFFFF,out:vec![]}}
 fn encode(&mut self,p0:u32,bit:usize){
   let bound=(self.range>>12)*p0;
   if bit==0 { self.range=bound; }
   else { let nl=self.low+bound as u64;
     if (nl>>32)!=0 { let mut i=self.out.len(); loop{ assert!(i>0,"carry underflow"); i-=1; if self.out[i]==0xFF{self.out[i]=0;}else{self.out[i]+=1;break;} } }
     self.low=nl&0xFFFFFFFF; self.range-=bound; }
   while self.range<(1<<24){ self.out.push((self.low>>24) as u8); self.low=(self.low<<8)&0xFFFFFFFF; self.range<<=8; }
 }
 fn finish(&mut self){ for _ in 0..4{ self.out.push((self.low>>24) as u8); self.low=(self.low<<8)&0xFFFFFFFF; } }
}
struct Dec<'a>{ code:u32, range:u32, inp:&'a [u8], pos:usize }
impl<'a> Dec<'a>{ fn new(inp:&'a [u8])->Self{ let mut code=0u32; let mut d=Dec{code:0,range:0xFFFFFFFF,inp,pos:0}; for _ in 0..4{ code=(code<<8)|d.next() as u32; } d.code=code; d }
 fn next(&mut self)->u8{ let b=if self.pos<self.inp.len(){self.inp[self.pos]}else{0}; self.pos+=1; b }
 fn decode(&mut self,p0:u32)->usize{ let bound=(self.range>>12)*p0; let bit;
   if self.code<bound { self.range=bound; bit=0 } else { self.code-=bound; self.range-=bound; bit=1 }
   while self.range<(1<<24){ self.code=(self.code<<8)|self.next() as u32; self.range<<=8; } bit }
}

fn compress(d:&[u8])->Vec<u8>{ let mut buf=vec![0u8;8]; buf.extend(d); let mut mo=Model::new(); let mut e=Enc::new(); let mut sl=[0usize;16];
 for pos in 8..buf.len(){ let byte=buf[pos]; let mut ctx=2u64;
   for k in (0..8).rev(){ let b=(byte>>k&1) as usize; let p0=mo.predict(&buf,pos,ctx,&mut sl); e.encode(p0,b); mo.update(&sl,b); ctx=ctx*2+b as u64; } }
 e.finish(); e.out }
fn decompress(c:&[u8],len:usize)->Vec<u8>{ let mut buf=vec![0u8;8]; let mut mo=Model::new(); let mut dc=Dec::new(c); let mut sl=[0usize;16];
 for _ in 0..len{ let mut ctx=2u64; let mut byte=0u8;
   for _ in 0..8{ let p0=mo.predict(&buf,buf.len(),ctx,&mut sl); let b=dc.decode(p0); mo.update(&sl,b); byte=byte*2+b as u8; ctx=ctx*2+b as u64; }
   buf.push(byte); }
 buf[8..].to_vec() }

fn main(){ let a:Vec<String>=env::args().collect(); let raw=fs::read(&a[1]).unwrap(); let d=flat(&raw);
 let c=compress(&d); let back=decompress(&c,d.len());
 println!("duz {} sikistirilmis {} oran {:.1}%", d.len(), c.len(), c.len() as f64*100.0/d.len() as f64);
 if back==d { println!("gidis-donus: TAMAM"); } else { println!("gidis-donus: HATA (ilk fark {})", (0..d.len()).find(|&i| i>=back.len()||back[i]!=d[i]).unwrap_or(d.len())); std::process::exit(1); }
 if a.len()>2 { let mut o=(d.len() as u32).to_le_bytes().to_vec(); o.extend(&c); fs::write(&a[2],&o).unwrap(); }
}
