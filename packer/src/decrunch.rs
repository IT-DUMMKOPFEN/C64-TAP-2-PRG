//! ACME source of the 6502 decrunchers. The same text is assembled
//! internally for packed PRGs and written out for the data mode.

use crate::Mode;

/// Number of zero page bytes the decruncher needs.
pub const ZP_BYTES: u16 = 11;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    De,
    En,
}

impl Lang {
    pub fn t<'a>(self, de: &'a str, en: &'a str) -> &'a str {
        match self {
            Lang::De => de,
            Lang::En => en,
        }
    }
}

/// Zero page symbol definitions, relative to the symbol `DC_ZP`.
pub fn zp_defs() -> String {
    "dc_src   = DC_ZP+0    ; 2 Bytes\n\
     dc_dst   = DC_ZP+2    ; 2 Bytes\n\
     dc_from  = DC_ZP+4    ; 2 Bytes\n\
     dc_len   = DC_ZP+6    ; 2 Bytes\n\
     dc_off   = DC_ZP+8    ; 2 Bytes\n\
     dc_bits  = DC_ZP+10   ; 1 Byte\n"
        .to_string()
}

/// The decrunch routine. Entry `dc_decrunch`: dc_src = packed data,
/// dc_dst = destination. Decrunches forward. Clobbers A, X, Y.
/// `fx`: extra code run once per token (effects while decrunching),
/// may clobber A and X.
pub fn routine(mode: Mode, lang: Lang, fx: &str) -> String {
    let mut s = String::new();
    match mode {
        Mode::Strong => {
            s += &format!(
                "; {}\n",
                lang.t("--- Entpacker \"Stark\" (Bitstrom, Gamma-Codes) ---", "--- Decruncher \"Strong\" (bit stream, gamma codes) ---")
            );
            s += "dc_decrunch\n        lda #$80\n        sta dc_bits\n        lda #1\n        sta dc_off\n        lda #0\n        sta dc_off+1\n";
            s += "dc_mstate\n";
            s += fx;
            s += "        jsr dc_getbit\n        bcs dc_newoff\n";
            s += &format!("; {}\n", lang.t("Literale kopieren", "copy literals"));
            s += "        jsr dc_gamma\n        lda dc_src\n        sta dc_from\n        lda dc_src+1\n        sta dc_from+1\n        jsr dc_copy\n        lda dc_from\n        sta dc_src\n        lda dc_from+1\n        sta dc_src+1\n";
            s += "        jsr dc_getbit\n        bcs dc_newoff\n";
            s += &format!("; {}\n", lang.t("Wiederholung mit letztem Offset", "repeat with last offset"));
            s += "        jsr dc_gamma\n        jmp dc_match\n";
            s += "dc_newoff\n        jsr dc_gamma\n        lda dc_len+1\n        bne dc_done\n        ldx dc_len\n        dex\n        stx dc_off+1\n        ldy #0\n        lda (dc_src),y\n        sta dc_off\n        inc dc_src\n        bne dc_no1\n        inc dc_src+1\ndc_no1\n        inc dc_off\n        bne dc_no2\n        inc dc_off+1\ndc_no2\n        jsr dc_gamma\n        inc dc_len\n        bne dc_match\n        inc dc_len+1\n";
            s += "dc_match\n        sec\n        lda dc_dst\n        sbc dc_off\n        sta dc_from\n        lda dc_dst+1\n        sbc dc_off+1\n        sta dc_from+1\n        jsr dc_copy\n        jmp dc_mstate\n";
            s += "dc_done\n        rts\n";
            s += &format!("; {}\n", lang.t("ein Bit holen (-> Carry)", "fetch one bit (-> carry)"));
            s += "dc_getbit\n        asl dc_bits\n        bne dc_gbok\n        ldy #0\n        lda (dc_src),y\n        inc dc_src\n        bne dc_gb1\n        inc dc_src+1\ndc_gb1\n        rol\n        sta dc_bits\ndc_gbok\n        rts\n";
            s += &format!("; {}\n", lang.t("Gamma-Zahl lesen (-> dc_len)", "read gamma number (-> dc_len)"));
            s += "dc_gamma\n        lda #1\n        sta dc_len\n        lda #0\n        sta dc_len+1\ndc_gloop\n        jsr dc_getbit\n        bcs dc_gdone\n        jsr dc_getbit\n        rol dc_len\n        rol dc_len+1\n        bcc dc_gloop\ndc_gdone\n        rts\n";
        }
        Mode::Fast => {
            s += &format!(
                "; {}\n",
                lang.t("--- Entpacker \"Schnell\" (byteweise) ---", "--- Decruncher \"Fast\" (byte oriented) ---")
            );
            s += "dc_decrunch\n";
            s += fx;
            s += "        ldy #0\n        lda (dc_src),y\n        sta dc_bits\n        jsr dc_incsrc\n        lsr\n        lsr\n        lsr\n        lsr\n        beq dc_nolit\n        jsr dc_ext\n";
            s += &format!("; {}\n", lang.t("Literale kopieren", "copy literals"));
            s += "        lda dc_src\n        sta dc_from\n        lda dc_src+1\n        sta dc_from+1\n        jsr dc_copy\n        lda dc_from\n        sta dc_src\n        lda dc_from+1\n        sta dc_src+1\n";
            s += "dc_nolit\n        ldy #0\n        lda (dc_src),y\n        sta dc_off\n        iny\n        lda (dc_src),y\n        sta dc_off+1\n        ora dc_off\n        beq dc_done\n        jsr dc_incsrc\n        jsr dc_incsrc\n        lda dc_bits\n        and #$0f\n        jsr dc_ext\n        clc\n        lda dc_len\n        adc #2\n        sta dc_len\n        bcc dc_m1\n        inc dc_len+1\ndc_m1\n";
            s += "        sec\n        lda dc_dst\n        sbc dc_off\n        sta dc_from\n        lda dc_dst+1\n        sbc dc_off+1\n        sta dc_from+1\n        jsr dc_copy\n        jmp dc_decrunch\n";
            s += "dc_done\n        rts\n";
            s += &format!("; {}\n", lang.t("Länge mit Erweiterungsbytes (A -> dc_len)", "length with extension bytes (A -> dc_len)"));
            s += "dc_ext\n        sta dc_len\n        ldy #0\n        sty dc_len+1\n        cmp #15\n        bne dc_exdone\ndc_exloop\n        lda (dc_src),y\n        jsr dc_incsrc\n        tax\n        clc\n        adc dc_len\n        sta dc_len\n        bcc dc_ex1\n        inc dc_len+1\ndc_ex1\n        cpx #255\n        beq dc_exloop\ndc_exdone\n        rts\n";
            s += "dc_incsrc\n        inc dc_src\n        bne dc_is1\n        inc dc_src+1\ndc_is1\n        rts\n";
        }
    }
    s += &format!(
        "; {}\n",
        lang.t("dc_len Bytes von (dc_from) nach (dc_dst) kopieren", "copy dc_len bytes from (dc_from) to (dc_dst)")
    );
    s += "dc_copy\n        ldy #0\n        ldx dc_len+1\n        beq dc_ctail\ndc_cpage\n        lda (dc_from),y\n        sta (dc_dst),y\n        iny\n        bne dc_cpage\n        inc dc_from+1\n        inc dc_dst+1\n        dex\n        bne dc_cpage\ndc_ctail\n        ldx dc_len\n        beq dc_cdone\ndc_cbyte\n        lda (dc_from),y\n        sta (dc_dst),y\n        iny\n        dex\n        bne dc_cbyte\n        tya\n        clc\n        adc dc_from\n        sta dc_from\n        bcc dc_c1\n        inc dc_from+1\ndc_c1\n        tya\n        clc\n        adc dc_dst\n        sta dc_dst\n        bcc dc_cdone\n        inc dc_dst+1\ndc_cdone\n        rts\n";
    s
}
