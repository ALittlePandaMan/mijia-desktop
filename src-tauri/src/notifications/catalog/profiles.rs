//! Reviewed private MIoT event layouts. Match the device revision AND all
//! wire fields. No inference from UI text or vendor descriptions at runtime.
//! In each signature the order is IID, name, type code and revision.
use super::vendor::Profile;

#[rustfmt::skip]
pub(super) fn lookup(model: &str, revision: &str, siid: u32) -> Option<Profile> {
    Some(match (model, revision, siid) {
        ("nwt.aircondition.26eaw1", "1", 9) => ("air-conditioner:0000A004", "nwt-spec", (9, "event-service", "00007802", 1), &[
            ((5, "filter-clean", "00005005", 1), &[], "滤网需清洗"),
        ]),
        ("xiaomi.airc.h64h00", "2", 9)
        | ("xiaomi.airc.h65h00", "2", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((22, "mosquito-tips-five", "00005001", 2), &[], "驱蚊滤网余量不足"),
            ((23, "mosquito-tips-zero", "00005002", 2), &[], "驱蚊滤网已耗尽"),
        ]),
        ("xiaomi.airc.f49h00", "2", 9)
        | ("xiaomi.airc.f55h00", "2", 9)
        | ("xiaomi.airc.h49h00", "2", 9)
        | ("xiaomi.airc.h55h00", "2", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((22, "mosquito-tips-five", "00005009", 2), &[], "驱蚊滤网余量不足"),
            ((23, "mosquito-tips-zero", "0000500a", 2), &[], "驱蚊滤网已耗尽"),
        ]),
        ("xiaomi.aircondition.m11", "1", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((22, "mosquito-tips-five", "0000500a", 1), &[], "驱蚊滤网余量不足"),
            ((23, "mosquito-tips-zero", "0000500b", 1), &[], "驱蚊滤网已耗尽"),
        ]),
        ("xiaomi.airc.h10h00", "1" | "2", 9)
        | ("xiaomi.airc.h10r00", "1" | "2", 9)
        | ("xiaomi.airc.r10h00", "1" | "2", 9)
        | ("xiaomi.airc.r27r00", "1" | "2" | "3", 9)
        | ("xiaomi.airc.r33r00", "1" | "2" | "3", 9)
        | ("xiaomi.airc.r35r00", "1" | "2" | "3", 9)
        | ("xiaomi.aircondition.c22", "1" | "2" | "3" | "4" | "5" | "6", 9)
        | ("xiaomi.aircondition.m10", "1" | "2" | "3", 9)
        | ("xiaomi.aircondition.m15", "1" | "2" | "3" | "4" | "5", 9)
        | ("xiaomi.aircondition.m16", "1" | "2" | "3" | "4" | "5", 9)
        | ("xiaomi.aircondition.m22", "1" | "2" | "3", 9)
        | ("xiaomi.aircondition.m27", "1", 9)
        | ("xiaomi.aircondition.m3", "1", 9)
        | ("xiaomi.aircondition.m4", "1" | "2" | "3" | "4" | "5" | "6", 9)
        | ("xiaomi.aircondition.m6", "1" | "2" | "3" | "4" | "5", 9)
        | ("xiaomi.aircondition.m7", "1", 9)
        | ("xiaomi.aircondition.m9", "1" | "2", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((22, "mosquito-tips-five", "0000500c", 1), &[], "驱蚊滤网余量不足"),
            ((23, "mosquito-tips-zero", "0000500d", 1), &[], "驱蚊滤网已耗尽"),
        ]),
        ("xiaomi.airc.h09h00", "1" | "2" | "3" | "4", 9)
        | ("xiaomi.airc.h09r00", "1" | "2" | "3" | "4", 9)
        | ("xiaomi.airc.h39h00", "1" | "2", 9)
        | ("xiaomi.airc.h43h00", "1" | "2", 9)
        | ("xiaomi.airc.r09h00", "1" | "2" | "3" | "4", 9)
        | ("xiaomi.airc.r34r00", "1" | "2" | "3" | "4", 9)
        | ("xiaomi.airc.r36r00", "1" | "2", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((22, "mosquito-tips-five", "0000500c", 1), &[], "驱蚊滤网余量不足"),
            ((23, "mosquito-tips-zero", "0000500d", 1), &[], "驱蚊滤网已耗尽"),
            ((25, "ifd-tips-five", "00005009", 1), &[], "MIFD净化模块余量不足"),
            ((26, "ifd-tips-zero", "00005007", 1), &[], "MIFD净化模块已耗尽"),
        ]),
        ("xiaomi.airc.h41h00", "1" | "2", 9)
        | ("xiaomi.airc.h45h00", "1" | "2", 9)
        | ("xiaomi.airc.r24r00", "1" | "2" | "3" | "4", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((22, "mosquito-tips-five", "0000500c", 1), &[], "驱蚊滤网余量不足"),
            ((23, "mosquito-tips-zero", "0000500d", 1), &[], "驱蚊滤网已耗尽"),
            ((25, "ifd-tips-five", "00005009", 1), &[], "MIFD净化模块余量不足"),
            ((26, "ifd-tips-zero", "0000500a", 1), &[], "MIFD净化模块已耗尽"),
        ]),
        ("xiaomi.aircondition.m27", "2" | "3" | "4", 9)
        | ("xiaomi.aircondition.m3", "2" | "3", 9)
        | ("xiaomi.aircondition.m7", "2" | "3" | "4", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((22, "mosquito-tips-five", "0000500c", 1), &[], "驱蚊滤网余量不足"),
            ((23, "mosquito-tips-zero", "0000500d", 1), &[], "驱蚊滤网已耗尽"),
            ((25, "ifd-tips-five", "00005009", 2), &[], "MIFD净化模块余量不足"),
            ((26, "ifd-tips-zero", "0000500a", 2), &[], "MIFD净化模块已耗尽"),
        ]),
        ("xiaomi.aircondition.m9", "3" | "4" | "5" | "6" | "7", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((22, "mosquito-tips-five", "0000500c", 1), &[], "驱蚊滤网余量不足"),
            ((23, "mosquito-tips-zero", "0000500d", 1), &[], "驱蚊滤网已耗尽"),
            ((25, "ifd-tips-five", "00005009", 3), &[], "MIFD净化模块余量不足"),
            ((26, "ifd-tips-zero", "00005007", 3), &[], "MIFD净化模块已耗尽"),
        ]),
        ("xiaomi.airc.h13r00", "1" | "2", 9)
        | ("xiaomi.aircondition.m19", "1" | "2", 9)
        | ("xiaomi.aircondition.m28", "1" | "2" | "3" | "4" | "5", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((22, "mosquito-tips-five", "00005015", 1), &[], "驱蚊滤网余量不足"),
            ((23, "mosquito-tips-zero", "00005016", 1), &[], "驱蚊滤网已耗尽"),
            ((25, "ifd-tips-five", "00005018", 1), &[], "MIFD净化模块余量不足"),
            ((26, "ifd-tips-zero", "00005019", 1), &[], "MIFD净化模块已耗尽"),
        ]),
        ("xiaomi.airc.ar02kk", "1" | "2" | "3", 9)
        | ("xiaomi.airc.ar02r1", "1" | "2" | "3" | "4", 9)
        | ("xiaomi.airc.ar03r1", "1" | "2" | "3" | "4", 9)
        | ("xiaomi.airc.ar04r1", "1" | "2" | "3", 9)
        | ("xiaomi.airc.ar05r1", "1" | "2" | "3", 9)
        | ("xiaomi.airc.ar06r1", "1" | "2", 9)
        | ("xiaomi.airc.ar07r1", "1" | "2", 9)
        | ("xiaomi.airc.ar08r1", "1" | "2", 9)
        | ("xiaomi.airc.ar09r1", "1" | "2", 9)
        | ("xiaomi.airc.ar13h1", "1" | "2", 9)
        | ("xiaomi.airc.ar14h1", "1" | "2", 9)
        | ("xiaomi.airc.ar19r1", "1" | "2", 9)
        | ("xiaomi.airc.axxxxx", "1" | "2" | "3", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((34, "filter-tips-five", "00005007", 1), &[], "除醛滤网余量不足"),
            ((35, "filter-tips-zero", "00005008", 1), &[], "除醛滤网已耗尽"),
        ]),
        ("zhimi.airfresh.ua1", "1", 8) => ("air-fresh:0000A012", "zhimi-spec", (8, "custom-serveice", "00007801", 1), &[
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
        ]),
        ("szdy.airfresh.n80", "1", 8) => ("air-fresh:0000A012", "szdy-spec", (8, "filter-service", "00007801", 1), &[
            ((1, "filter-replace-alert", "00005001", 1), &[], "滤芯需要更换"),
            ((2, "filter-replace-noti", "00005002", 1), &[], "滤芯即将到期"),
        ]),
        ("zhimi.airpurifier.oa1", "1", 5) => ("air-purifier:0000A007", "zhimi-spec", (5, "other", "00007801", 1), &[
            ((4, "filter-eof", "00005004", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.rma4", "1:0000D050", 8) => ("air-purifier:0000A007", "xiaomi-spec", (8, "custom-service", "00007801", 1), &[
            ((4, "filter-exhausted", "00005002", 1), &[], "滤芯耗尽"),
        ]),
        ("zhimi.airp.rma2", "1", 8)
        | ("zhimi.airp.rmb3", "1", 8) => ("air-purifier:0000A007", "zhimi-spec", (8, "custom-service", "00007801", 1), &[
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.rmb4", "1:0000D050", 8)
        | ("xiaomi.airp.rmb4m", "1:0000D050", 8) => ("air-purifier:0000A007", "xiaomi-spec", (8, "custom-service", "00007802", 1), &[
            ((4, "filter-exhausted", "00005003", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.cpa4", "1" | "2", 9) => ("air-purifier:0000A007", "xiaomi-spec", (9, "custom-service", "00007801", 1), &[
            ((3, "filter-exhausted", "00005003", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.mea1", "1", 9) => ("air-purifier:0000A007", "xiaomi-spec", (9, "custom-service", "00007801", 1), &[
            ((5, "filter-exhausted", "00005003", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.meb1", "1:0000D050", 9)
        | ("xiaomi.airp.meb2", "1:0000D050", 9) => ("air-purifier:0000A007", "xiaomi-spec", (9, "custom-service", "00007801", 1), &[
            ((5, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.mp4", "1", 9)
        | ("xiaomi.airp.va2b", "1", 9) => ("air-purifier:0000A007", "xiaomi-spec", (9, "custom-service", "00007801", 1), &[
            ((5, "filter-exhausted", "00005005", 1), &[], "滤芯耗尽"),
        ]),
        ("zhimi.airp.mb4a", "1", 9)
        | ("zhimi.airp.rma3", "1", 9)
        | ("zhimi.airp.za3", "1", 9)
        | ("zhimi.airpurifier.mb4", "1", 9) => ("air-purifier:0000A007", "zhimi-spec", (9, "custom-service", "00007801", 1), &[
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
        ]),
        ("zhimi.airp.cpa4", "1", 9)
        | ("zhimi.airp.mb5", "1", 9)
        | ("zhimi.airp.mb5a", "1", 9)
        | ("zhimi.airp.mea1", "1" | "2", 9)
        | ("zhimi.airp.meb1", "1", 9)
        | ("zhimi.airp.mp4", "1", 9)
        | ("zhimi.airp.mp4a", "1", 9)
        | ("zhimi.airp.rmb1", "1" | "2", 9)
        | ("zhimi.airp.va2", "1", 9)
        | ("zhimi.airp.va2a", "1", 9)
        | ("zhimi.airp.vb4", "1" | "2", 9)
        | ("zhimi.airpurifier.rma1", "1", 9) => ("air-purifier:0000A007", "zhimi-spec", (9, "custom-service", "00007801", 1), &[
            ((5, "filter-exhausted", "00005005", 1), &[], "滤芯耗尽"),
        ]),
        ("zhimi.airp.ua1", "1", 9)
        | ("zhimi.airp.ua1a", "1", 9) => ("air-purifier:0000A007", "zhimi-spec", (9, "custom-service", "00007801", 1), &[
            ((5, "filter-exhausted", "00005005", 1), &[], "自洁滤芯耗尽"),
            ((6, "filter-exhausted", "00005006", 1), &[], "碳素阵列滤芯耗尽"),
            ((7, "filter-exhausted", "00005007", 1), &[], "耐久滤芯耗尽"),
        ]),
        ("zhimi.airp.ua1a", "2", 9) => ("air-purifier:0000A007", "zhimi-spec", (9, "custom-service", "00007801", 1), &[
            ((5, "filter-exhausted", "00005005", 1), &[], "自洁滤芯耗尽"),
            ((6, "filter-exhausted", "00005006", 1), &[], "碳素阵列滤芯耗尽"),
            ((7, "filter-exhausted", "00005007", 1), &[], "耐久滤芯耗尽"),
            ((8, "filter-clean", "00005008", 2), &[], "初效滤网需清洁"),
        ]),
        ("zhimi.airp.ua1a", "3" | "4", 9) => ("air-purifier:0000A007", "zhimi-spec", (9, "custom-service", "00007801", 1), &[
            ((5, "filter-exhausted", "00005005", 1), &[], "自洁滤芯耗尽"),
            ((6, "filter-exhausted", "00005006", 1), &[], "碳素阵列滤芯耗尽"),
            ((7, "filter-exhausted", "00005007", 1), &[], "耐久滤芯耗尽"),
            ((8, "filter-clean", "00005008", 2), &[], "初效滤网需清洁"),
            ((10, "particle-abnormal", "0000500a", 3), &[], "烟雾异常报警"),
        ]),
        ("zhimi.airp.ua1", "2", 9) => ("air-purifier:0000A007", "zhimi-spec", (9, "custom-service", "00007801", 1), &[
            ((5, "filter-exhausted", "00005005", 1), &[], "自洁滤芯耗尽"),
            ((6, "filter-exhausted", "00005006", 1), &[], "碳素阵列滤芯耗尽"),
            ((7, "filter-exhausted", "00005007", 1), &[], "耐久滤芯耗尽"),
            ((9, "particle-abnormal", "00005009", 2), &[], "附近PM2.5异常"),
        ]),
        ("zhimi.airp.ua1", "3" | "4", 9) => ("air-purifier:0000A007", "zhimi-spec", (9, "custom-service", "00007801", 1), &[
            ((5, "filter-exhausted", "00005005", 1), &[], "自洁滤芯耗尽"),
            ((6, "filter-exhausted", "00005006", 1), &[], "碳素阵列滤芯耗尽"),
            ((7, "filter-exhausted", "00005007", 1), &[], "耐久滤芯耗尽"),
            ((9, "particle-abnormal", "00005009", 2), &[], "附近PM2.5异常"),
            ((10, "particle-abnormal", "0000500a", 3), &[], "烟雾异常报警"),
        ]),
        ("zhimi.airp.ja2", "1", 9) => ("air-purifier:0000A007", "zhimi-spec", (9, "custom-service", "00007801", 1), &[
            ((5, "filter-exhausted", "00005005", 1), &[], "除尘滤芯耗尽"),
        ]),
        ("xiaomi.airp.cpa4m", "1:0000D050", 9) => ("air-purifier:0000A007", "xiaomi-spec", (9, "custom-service", "00007802", 1), &[
            ((3, "filter-exhausted", "00005003", 1), &[], "滤芯耗尽"),
        ]),
        ("zhimi.airp.mb3a", "1", 9)
        | ("zhimi.airpurifier.mb3", "1" | "2", 9) => ("air-purifier:0000A007", "zhimi-spec", (9, "filter-time", "00007802", 1), &[
            ((1, "filter-eof", "00005001", 1), &[], "滤芯耗尽"),
        ]),
        ("zhimi.airpurifier.xa1", "1" | "2", 9) => ("air-purifier:0000A007", "zhimi-spec", (9, "filter-time", "00007805", 1), &[
            ((1, "filter-eof", "00005001", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.vb2b", "1:0000D050", 10)
        | ("xiaomi.airp.vb2c", "1:0000D050", 10) => ("air-purifier:0000A007", "xiaomi-spec", (10, "custom-service", "00007801", 1), &[
            ((1, "motor-stuck", "00005001", 1), &[], "电机卡转"),
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.ua1b", "1:0000D050" | "2:0000D050", 10) => ("air-purifier:0000A007", "xiaomi-spec", (10, "custom-service", "00007801", 1), &[
            ((1, "motor-stuck", "00005001", 1), &[], "电机卡转"),
            ((4, "filter-exhausted", "00005004", 1), &[], "自洁滤芯耗尽"),
            ((5, "filter-exhausted", "00005005", 1), &[], "碳素滤芯耗尽"),
            ((6, "filter-exhausted", "00005006", 1), &[], "耐久滤芯耗尽"),
            ((7, "filter-clean", "00005007", 1), &[], "初效滤网需清洁"),
            ((8, "particle-abnormal", "00005008", 1), &[], "烟雾异常报警"),
        ]),
        ("xiaomi.airp.cpa5", "1:0000D050", 10)
        | ("xiaomi.airp.cpc5", "1:0000D050", 10) => ("air-purifier:0000A007", "xiaomi-spec", (10, "custom-service", "00007801", 1), &[
            ((2, "filter-exhausted", "00005002", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.ua3", "1" | "2", 10) => ("air-purifier:0000A007", "xiaomi-spec", (10, "custom-service", "00007801", 1), &[
            ((4, "filter-exhausted", "00005004", 1), &[], "全效复合滤芯耗尽"),
            ((5, "filter-exhausted", "00005005", 1), &[], "碳素阵列滤芯耗尽"),
            ((6, "filter-exhausted", "00005006", 1), &[], "中效复合滤芯耗尽"),
            ((7, "filter-clean", "00005007", 1), &[], "初效滤网需清洁"),
            ((8, "particle-abnormal", "00005008", 1), &[], "烟雾异常报警"),
            ((9, "motor-stuck", "00005009", 1), &[], "电机卡转"),
        ]),
        ("xiaomi.airp.ua3a", "1:0000D050", 10)
        | ("xiaomi.airp.ua3b", "1:0000D050", 10) => ("air-purifier:0000A007", "xiaomi-spec", (10, "custom-service", "00007801", 1), &[
            ((4, "filter-exhausted", "00005004", 1), &[], "全效复合滤芯耗尽"),
            ((5, "filter-exhausted", "00005005", 1), &[], "碳素阵列滤芯耗尽"),
            ((6, "filter-exhausted", "00005006", 1), &[], "中效复合滤芯耗尽"),
            ((7, "filter-clean", "00005007", 1), &[], "初效滤网需清洁"),
            ((8, "particle-abnormal", "00005008", 1), &[], "颗粒物数据异常"),
            ((9, "motor-stuck", "00005009", 1), &[], "电机卡转"),
        ]),
        ("zhimi.airp.ja1", "1", 11)
        | ("zhimi.airp.jc1", "1", 11) => ("air-purifier:0000A007", "zhimi-spec", (11, "custom", "00007803", 1), &[
            ((2, "motor-stuck", "00005002", 1), &[], "电机卡转"),
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.rmb3", "1:0000D050", 11) => ("air-purifier:0000A007", "xiaomi-spec", (11, "custom-service", "00007802", 1), &[
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.va4", "1", 11)
        | ("xiaomi.airp.va4a", "1:0000D050", 11) => ("air-purifier:0000A007", "xiaomi-spec", (11, "habit", "00007802", 1), &[
            ((2, "filter-exhausted", "00005002", 1), &[], "滤芯耗尽"),
            ((3, "motor-stuck", "00005003", 1), &[], "电机卡转"),
        ]),
        ("xiaomi.airp.va6", "1:0000D050" | "2:0000D050", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007803", 1), &[
            ((2, "filter-exhausted", "00005002", 1), &[], "滤芯耗尽"),
            ((3, "particle-abnormal", "00005003", 1), &[], "附近PM2.5异常"),
        ]),
        ("xiaomi.airp.rma6", "1:0000D050", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007803", 1), &[
            ((4, "filter-exhausted", "00005002", 1), &[], "滤芯耗尽"),
            ((5, "particle-abnormal", "00005003", 1), &[], "附近PM2.5异常"),
        ]),
        ("xiaomi.airp.sa6", "1:0000D050", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007803", 1), &[
            ((4, "filter-exhausted", "00005004", 1), &[], "装修滤芯耗尽"),
            ((7, "filter-exhausted", "00005007", 1), &[], "抗菌除敏芯耗尽"),
            ((8, "filter-exhausted", "00005008", 1), &[], "高效除醛芯耗尽"),
            ((9, "filter-exhausted", "00005009", 1), &[], "多效净味芯耗尽"),
            ((10, "particle-abnormal", "0000500a", 1), &[], "烟雾异常报警"),
        ]),
        ("xiaomi.airp.pa1", "1:0000D050" | "2:0000D050", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007804", 1), &[
            ((1, "motor-stuck", "00005001", 1), &[], "电机卡转"),
            ((3, "filter-exhausted", "00005003", 1), &[], "滤芯耗尽"),
            ((4, "particle-abnormal", "00005004", 1), &[], "颗粒物数据异常"),
        ]),
        ("xiaomi.airp.mb5", "1:0000D050", 13)
        | ("xiaomi.airp.mp5", "1", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007804", 1), &[
            ((1, "motor-stuck", "00005001", 1), &[], "电机卡转"),
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.va3a", "1:0000D050", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007804", 1), &[
            ((1, "motor-stuck", "00005001", 1), &[], "电机卡转"),
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
            ((5, "particle-abnormal", "00005005", 1), &[], "附近PM2.5异常"),
        ]),
        ("xiaomi.airp.mp5b", "1:0000D050", 13)
        | ("xiaomi.airp.va3", "1" | "2", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007804", 1), &[
            ((1, "motor-stuck", "00005001", 1), &[], "电机卡转"),
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
            ((6, "particle-abnormal", "00005006", 1), &[], "附近PM2.5异常"),
        ]),
        ("xiaomi.airp.mp5", "2", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007804", 1), &[
            ((1, "motor-stuck", "00005001", 1), &[], "电机卡转"),
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
            ((6, "particle-abnormal", "00005006", 2), &[], "附近PM2.5异常"),
        ]),
        ("xiaomi.airp.va4a", "1:0000D050", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007804", 1), &[
            ((1, "particle-abnormal", "00005001", 1), &[], "颗粒物数据异常"),
        ]),
        ("xiaomi.airp.mc6", "1:0000D050", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007804", 1), &[
            ((4, "filter-exhausted", "00005002", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.ma6", "1:0000D050", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007804", 1), &[
            ((4, "filter-exhausted", "00005002", 1), &[], "滤芯耗尽"),
            ((5, "particle-abnormal", "00005003", 1), &[], "附近PM2.5异常"),
        ]),
        ("xiaomi.airp.mp6", "1:0000D050" | "2:0000D050", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007804", 1), &[
            ((4, "filter-exhausted", "00005003", 1), &[], "滤芯耗尽"),
            ((5, "particle-abnormal", "00005004", 1), &[], "附近PM2.5异常"),
        ]),
        ("xiaomi.airp.mb6", "1:0000D050", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007804", 1), &[
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.va3b", "1:0000D050", 13)
        | ("xiaomi.airp.va5", "1:0000D050" | "2:0000D050", 13) => ("air-purifier:0000A007", "xiaomi-spec", (13, "custom-service", "00007804", 1), &[
            ((4, "filter-exhausted", "00005004", 1), &[], "滤芯耗尽"),
            ((5, "particle-abnormal", "00005005", 1), &[], "附近PM2.5异常"),
        ]),
        ("zhimi.airp.ua2", "1", 13) => ("air-purifier:0000A007", "zhimi-spec", (13, "custom-service", "00007804", 1), &[
            ((4, "filter-exhausted", "00005004", 1), &[], "左侧滤芯耗尽"),
            ((5, "filter-exhausted", "00005005", 1), &[], "右侧滤芯耗尽"),
            ((7, "particle-abnormal", "00005007", 1), &[], "附近PM2.5异常"),
        ]),
        ("zhimi.airp.ua2", "2" | "3", 13) => ("air-purifier:0000A007", "zhimi-spec", (13, "custom-service", "00007804", 1), &[
            ((4, "filter-exhausted", "00005004", 1), &[], "左侧滤芯耗尽"),
            ((5, "filter-exhausted", "00005005", 1), &[], "右侧滤芯耗尽"),
            ((7, "particle-abnormal", "00005007", 1), &[], "附近PM2.5异常"),
            ((8, "particle-abnormal", "00005008", 2), &[], "颗粒物数据异常"),
        ]),
        ("zhimi.airp.sa4", "1", 13) => ("air-purifier:0000A007", "zhimi-spec", (13, "habit", "00007803", 1), &[
            ((2, "filter-exhausted", "00005002", 1), &[], "左滤芯耗尽"),
            ((4, "motor-stuck", "00005004", 1), &[], "电机卡转"),
        ]),
        ("zhimi.airp.sa4", "2", 13) => ("air-purifier:0000A007", "zhimi-spec", (13, "habit", "00007803", 1), &[
            ((2, "filter-exhausted", "00005002", 1), &[], "左滤芯耗尽"),
            ((4, "motor-stuck", "00005004", 1), &[], "电机卡转"),
            ((8, "particle-abnormal", "00005008", 2), &[], "附近PM2.5异常"),
        ]),
        ("zhimi.airp.za4", "1:0000D050", 16)
        | ("zhimi.airp.za5", "1:0000D050", 16) => ("air-purifier:0000A007", "zhimi-spec", (16, "custom-service", "00007801", 1), &[
            ((2, "filter-exhausted", "00005002", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.airp.ua4", "1:0000D050", 17) => ("air-purifier:0000A007", "xiaomi-spec", (17, "custom-service", "00007801", 1), &[
            ((2, "filter-exhausted", "00005002", 1), &[], "除味滤芯耗尽"),
            ((4, "filter-exhausted", "00005004", 1), &[], "复合滤芯耗尽"),
            ((5, "filter-exhausted", "00005005", 1), &[], "除菌滤芯耗尽"),
        ]),
        ("lumi.airer.acn02", "1", 7) => ("airer:0000A00D", "lumi-spec", (7, "device-protect", "00007804", 1), &[
            ((1, "overload-alarm", "00005001", 1), &[], "晾衣架超重"),
        ]),
        ("yeelink.bhf_light.v6", "1" | "2", 4) => ("bath-heater:0000A028", "yeelink-spec", (4, "notify", "00007801", 1), &[
            ((1, "fan-error", "00005001", 1), &[], "风机异常"),
            ((5, "over-temperature", "00005005", 1), &[], "温度过高"),
        ]),
        ("xiaomi.bhf_light.v2", "1", 4) => ("bath-heater:0000A028", "xiaomi-spec", (4, "yl-bath-heater", "00007801", 1), &[
            ((4, "low-battery", "00005004", 1), &[], "设备报告低电量"),
        ]),
        ("xiaomi.bhf_light.v1", "1", 4) => ("bath-heater:0000A028", "xiaomi-spec", (4, "yl-bath-heater", "00007801", 1), &[
            ((4, "overtemp", "00005004", 1), &[], "温度过高"),
            ((5, "fan-error", "00005005", 1), &[], "风机异常"),
        ]),
        ("yeelink.bhf_light.v11", "1", 4) => ("bath-heater:0000A028", "yeelink-spec", (4, "yl-bath-heater", "00007801", 1), &[
            ((4, "low-battery", "00005004", 1), &[], "设备报告低电量"),
        ]),
        ("yeelink.bhf_light.v13", "1" | "2", 4)
        | ("yeelink.bhf_light.v17", "1", 4) => ("bath-heater:0000A028", "yeelink-spec", (4, "yl-bath-heater", "00007801", 1), &[
            ((4, "overtemp", "00005004", 1), &[], "温度过高"),
            ((5, "fan-error", "00005005", 1), &[], "风机异常"),
        ]),
        ("xiaomi.bhf_light.g2", "1", 11) => ("bath-heater:0000A028", "xiaomi-spec", (11, "yl-bath", "00007801", 1), &[
            ((1, "low-battery", "00005001", 1), &[], "遥控器电量低"),
        ]),
        ("mxiang.camera.mwc11", "1" | "2" | "3" | "4", 3) => ("camera:0000A01C", "mxiang-spec", (3, "camera-control-sub", "00007801", 1), &[
            ((1, "lowpower", "00005001", 1), &[((4, "battery", "00000004", 1), "uint8")], "设备报告低电量"),
            ((2, "hightmpt", "00005002", 1), &[], "温度过高"),
            ((3, "lowtmpt", "00005003", 1), &[], "温度过低"),
        ]),
        ("mxiang.camera.mod11", "1" | "2", 4)
        | ("mxiang.camera.mod13", "1" | "2", 4) => ("camera:0000A01C", "mxiang-spec", (4, "camera-control-sub", "00007801", 1), &[
            ((3, "event-ele-fence", "00005003", 1), &[], "电子围栏报警"),
        ]),
        ("mxiang.camera.mwc11", "1" | "2" | "3" | "4", 4) => ("camera:0000A01C", "mxiang-spec", (4, "motion-detection-sub", "00007802", 1), &[
            ((2, "be-moved", "00005002", 1), &[], "摄像机被移动"),
        ]),
        ("isa.camera.700sa", "1", 6)
        | ("isa.camera.cw500", "1" | "2", 6) => ("camera:0000A01C", "isa-spec", (6, "other-functions", "00007801", 1), &[
            ((4, "people-near-car", "00005004", 1), &[], "有人靠近车辆"),
            ((8, "people-in-fence", "00005008", 1), &[], "有人进入围栏"),
            ((9, "people-out-fence", "00005009", 1), &[], "有人离开围栏"),
        ]),
        ("isa.camera.500dh", "1", 6)
        | ("isa.camera.hlmax", "1" | "2", 6) => ("camera:0000A01C", "isa-spec", (6, "other-functions", "00007801", 1), &[
            ((7, "people-near-car-dome", "00005007", 1), &[], "球机检测到有人靠近车辆"),
            ((8, "people-near-car-box", "00005008", 1), &[], "枪机检测到有人靠近车辆"),
            ((14, "people-in-fence-dome", "0000500e", 1), &[], "球机检测到有人进入围栏"),
            ((15, "people-in-fence-box", "0000500f", 1), &[], "枪机检测到有人进入围栏"),
            ((16, "people-out-fence-dom", "00005010", 1), &[], "球机检测到有人离开围栏"),
            ((17, "people-out-fence-box", "00005011", 1), &[], "枪机检测到有人离开围栏"),
        ]),
        ("chuangmi.camera.ipc022", "1", 7) => ("camera:0000A01C", "chuangmi-spec", (7, "chuangmi-ai", "00007801", 1), &[
            ((1, "no-human-alarm", "00005001", 1), &[((9, "chuangmi-clocks-key", "00000008", 1), "string")], "长时间无人出现"),
        ]),
        ("loock.camera.c1k", "1" | "2", 7) => ("camera:0000A01C", "loock-spec", (7, "home-help", "00007802", 1), &[
            ((1, "noone-longtime-event", "00005001", 1), &[], "长时间无人出现"),
        ]),
        ("chuangmi.camera.039a01", "1" | "2", 7)
        | ("chuangmi.camera.039a04", "1", 7)
        | ("chuangmi.camera.049a01", "1" | "2", 7) => ("camera:0000A01C", "chuangmi-spec", (7, "imi-alarm", "00007801", 1), &[
            ((1, "no-human-alarm", "00005001", 1), &[((2, "alarm-clocks-key", "00000002", 1), "string")], "长时间无人出现"),
            ((2, "baby-wakeup", "00005002", 1), &[], "宝宝醒来"),
        ]),
        ("chuangmi.camera.051a01", "1", 8) => ("camera:0000A01C", "chuangmi-spec", (8, "ai-scene", "00007802", 1), &[
            ((7, "unkonw-face", "00005007", 1), &[], "检测到陌生人脸"),
            ((8, "known-face", "00005008", 1), &[((1, "figureid", "00000001", 1), "string")], "识别到熟人"),
        ]),
        ("chuangmi.camera.046b02", "1", 8) => ("camera:0000A01C", "chuangmi-spec", (8, "home-event", "00007802", 1), &[
            ((1, "fence-in", "00005001", 1), &[], "有人进入围栏"),
            ((2, "fence-out", "00005002", 1), &[], "有人离开围栏"),
            ((3, "fence-cross", "00005003", 1), &[], "有人穿越围栏"),
            ((4, "boundary-cross", "00005004", 1), &[], "检测到越界"),
        ]),
        ("isa.camera.hlzoom", "1", 8) => ("camera:0000A01C", "isa-spec", (8, "intelligent-scene", "00007802", 1), &[
            ((4, "people-near-car", "00005004", 1), &[], "有人靠近车辆"),
            ((8, "people-in-fence", "00005008", 1), &[], "有人进入围栏"),
            ((9, "people-out-fence", "00005009", 1), &[], "有人离开围栏"),
        ]),
        ("chuangmi.camera.040a02", "1", 8) => ("camera:0000A01C", "chuangmi-spec", (8, "local-algo", "00007802", 1), &[
            ((1, "boundary-cross", "00005001", 1), &[], "检测到越界"),
            ((2, "key-area-people", "00005002", 1), &[], "重点区域有人"),
        ]),
        ("chuangmi.camera.ipc022", "1", 9) => ("camera:0000A01C", "chuangmi-spec", (9, "ai-scene", "00007803", 1), &[
            ((4, "known-face-occur", "00005004", 1), &[((1, "figureid", "00000001", 1), "string")], "出现已识别人脸"),
            ((5, "unknown-face-occur", "00005005", 1), &[], "出现未识别人脸"),
        ]),
        ("chuangmi.camera.055a02", "1" | "2", 9)
        | ("chuangmi.camera.055c02", "1" | "2", 9) => ("camera:0000A01C", "chuangmi-spec", (9, "fav-area", "00007801", 1), &[
            ((1, "boundary-cross", "00005001", 1), &[], "检测到越界"),
            ((2, "key-area-people", "00005002", 1), &[], "重点区域有人"),
        ]),
        ("chuangmi.camera.051a01", "1", 11) => ("camera:0000A01C", "chuangmi-spec", (11, "smart-care", "00007805", 1), &[
            ((1, "key-area-human", "00005001", 1), &[], "重点区域有人"),
            ((2, "baby-woke-up", "00005002", 1), &[], "宝宝醒来"),
            ((3, "long-time-no-human", "00005003", 1), &[((4, "smart-care-clock-key", "00000004", 1), "string")], "长时间无人出现"),
        ]),
        ("midr.camera.bw300", "1", 12)
        | ("midr.camera.bw400", "1", 12)
        | ("midr.camera.bw400g", "1", 12) => ("camera:0000A01C", "midr-spec", (12, "banya-ipc", "00007801", 1), &[
            ((1, "low-temperature", "00005001", 1), &[], "温度过低"),
            ((2, "high-temperature", "00005002", 1), &[], "温度过高"),
            ((5, "ultra-low-battery", "00005005", 1), &[], "电量低于5%"),
        ]),
        ("chuangmi.camera.079ac1", "1:0000D070" | "2:0000D070" | "3:0000D070", 16)
        | ("chuangmi.camera.079ae2", "1:0000D070" | "2:0000D070", 16)
        | ("chuangmi.camera.112ae1", "1:0000D070", 16) => ("camera:0000A01C", "chuangmi-spec", (16, "family-guard", "00007801", 1), &[
            ((1, "long-time-no-human", "00005001", 1), &[((3, "clock-key", "00000002", 1), "string")], "家人守护长时间无人出现"),
        ]),
        ("xiaomi.camera.083ac1", "1:0000D070" | "2:0000D070", 16)
        | ("xiaomi.camera.083ae2", "1:0000D070", 16) => ("camera:0000A01C", "xiaomi-spec", (16, "family-guard", "00007801", 1), &[
            ((1, "long-time-no-humang", "00005001", 1), &[((2, "clock-key", "00000002", 1), "string")], "家人守护长时间无人出现"),
        ]),
        ("chuangmi.camera.81ac1", "2" | "3" | "4" | "5", 16) => ("camera:0000A01C", "chuangmi-spec", (16, "family-guard", "00007801", 2), &[
            ((1, "long-time-no-human", "00005001", 2), &[((2, "clock-key", "00000002", 2), "string")], "家人守护长时间无人出现"),
        ]),
        ("chuangmi.camera.069a01", "1", 16) => ("camera:0000A01C", "chuangmi-spec", (16, "sd-status", "00007802", 1), &[
            ((1, "need-format", "00005001", 1), &[], "存储卡需格式化"),
            ((2, "full-unusable", "00005002", 1), &[], "存储卡空间不足"),
            ((3, "volume-not-enough", "00005003", 1), &[], "存储卡容量过小"),
        ]),
        ("chuangmi.camera.069a01", "2" | "3" | "4", 16) => ("camera:0000A01C", "chuangmi-spec", (16, "sd-status", "00007802", 1), &[
            ((1, "need-format", "00005001", 1), &[], "存储卡需格式化"),
            ((2, "full-unusable", "00005002", 1), &[], "存储卡空间不足"),
            ((3, "volume-not-enough", "00005003", 1), &[], "存储卡容量过小"),
            ((4, "file-err", "00005004", 2), &[], "存储卡文件异常"),
            ((5, "incompatible", "00005005", 2), &[], "存储卡不兼容"),
            ((6, "abnormal", "00005006", 2), &[], "存储卡异常"),
        ]),
        ("chuangmi.camera.055c02", "1" | "2", 16) => ("camera:0000A01C", "chuangmi-spec", (16, "sd-status", "00007809", 1), &[
            ((1, "need-format", "00005001", 1), &[], "存储卡需格式化"),
            ((2, "full-unusable", "00005002", 1), &[], "存储卡空间不足"),
            ((3, "volume-not-enough", "00005003", 1), &[], "存储卡容量过小"),
        ]),
        ("chuangmi.camera.066a01", "1" | "2", 18) => ("camera:0000A01C", "chuangmi-spec", (18, "ai-self", "00007803", 1), &[
            ((6, "mouth-nose-cover", "00005006", 1), &[], "检测到口鼻遮挡"),
        ]),
        ("chuangmi.camera.066a01", "3" | "4", 18) => ("camera:0000A01C", "chuangmi-spec", (18, "ai-self", "00007803", 1), &[
            ((6, "mouth-nose-cover", "00005006", 1), &[], "检测到口鼻遮挡"),
            ((7, "baby-sleep", "00005001", 3), &[], "宝宝入睡"),
            ((8, "baby-wakeup", "00005002", 3), &[], "宝宝醒来"),
            ((9, "mouth-nose-cover", "00005003", 3), &[], "检测到口鼻遮挡"),
        ]),
        ("chuangmi.camera.115ac1", "1:0000D02E", 19) => ("camera:0000A01C", "chuangmi-spec", (19, "custom-function", "00007802", 1), &[
            ((1, "non-motor-detected", "00005001", 1), &[], "检测到非机动车"),
        ]),
        ("xiaomi.camera.083ac1", "1:0000D070", 19)
        | ("xiaomi.camera.083ae2", "1:0000D070", 19) => ("camera:0000A01C", "xiaomi-spec", (19, "other-functions", "00007802", 1), &[
            ((1, "no-huamn-appear", "00005001", 1), &[((1, "long-time-no-humang", "00000001", 1), "uint8")], "无人移动"),
        ]),
        ("xiaomi.camera.083ac1", "2:0000D070", 19) => ("camera:0000A01C", "xiaomi-spec", (19, "other-functions", "00007802", 1), &[
            ((1, "no-huamn-appear", "00005001", 1), &[((1, "long-time-no-humang", "00000001", 1), "uint8")], "无人移动"),
            ((2, "reid-event", "00005002", 2), &[((3, "identity-reid", "00000003", 2), "string"), ((4, "time", "00000004", 2), "uint32")], "识别到人物身份"),
        ]),
        ("chuangmi.camera.81ac1", "3" | "4" | "5", 19) => ("camera:0000A01C", "chuangmi-spec", (19, "other-functions", "00007802", 3), &[
            ((1, "no-human-appear", "00005001", 3), &[((1, "long-time-no-human", "00000001", 3), "uint8")], "无人移动"),
        ]),
        ("xiaomi.camera.pc02", "1:0000D070" | "2:0000D070" | "3:0000D070" | "4:0000D070", 19) => ("camera:0000A01C", "xiaomi-spec", (19, "other-functions", "00007808", 1), &[
            ((2, "reid-event", "00005001", 1), &[((3, "identity-reid", "00000002", 1), "string"), ((4, "time", "00000003", 1), "uint32")], "识别到人物身份"),
        ]),
        ("chuangmi.camera.068ac1", "1:0000D02E" | "2:0000D02E" | "3:0000D02E" | "4:0000D02E", 20) => ("camera:0000A01C", "chuangmi-spec", (20, "custom-function", "00007802", 1), &[
            ((1, "non-motor-motion", "00005001", 1), &[], "检测到非机动车"),
        ]),
        ("chuangmi.camera.072ae2", "1:0000D070", 20)
        | ("chuangmi.camera.111ac1", "1:0000D070", 20)
        | ("chuangmi.camera.111ae1", "1:0000D070", 20)
        | ("chuangmi.camera.72ac1", "1", 20) => ("camera:0000A01C", "chuangmi-spec", (20, "other-functions", "00007802", 1), &[
            ((1, "no-human-appear", "00005001", 1), &[((2, "no-human-inteval", "00000002", 1), "uint8")], "无人移动"),
        ]),
        ("chuangmi.camera.065ac1", "1:0000D02E", 22) => ("camera:0000A01C", "chuangmi-spec", (22, "custom-function", "00007802", 1), &[
            ((1, "non-motor-motion", "00005001", 1), &[], "检测到非机动车"),
        ]),
        ("chuangmi.camera.066a01", "1" | "2", 22) => ("camera:0000A01C", "chuangmi-spec", (22, "notification-manager", "00007806", 1), &[
            ((2, "covered-face-event", "00005002", 1), &[], "检测到口鼻遮挡"),
            ((6, "fence-in-event", "00005006", 1), &[], "有人进入围栏"),
            ((7, "fence-out-event", "00005007", 1), &[], "有人离开围栏"),
            ((9, "people-cough-event", "00005009", 1), &[], "检测到咳嗽声"),
        ]),
        ("chuangmi.camera.066a01", "3" | "4", 22) => ("camera:0000A01C", "chuangmi-spec", (22, "notification-manager", "00007806", 1), &[
            ((2, "covered-face-event", "00005002", 1), &[], "检测到口鼻遮挡"),
            ((6, "fence-in-event", "00005006", 1), &[], "有人进入围栏"),
            ((7, "fence-out-event", "00005007", 1), &[], "有人离开围栏"),
            ((9, "people-cough-event", "00005009", 1), &[], "检测到咳嗽声"),
            ((12, "baby-asleep-event", "00005004", 3), &[], "宝宝入睡"),
            ((13, "baby-woke-up-event", "00005005", 3), &[], "宝宝醒来"),
        ]),
        ("chuangmi.camera.077ac1", "1:0000D070", 24) => ("camera:0000A01C", "chuangmi-spec", (24, "family-guard", "00007801", 1), &[
            ((1, "long-time-no-human", "00005001", 1), &[((2, "clock-key", "00000002", 1), "string")], "家人守护长时间无人出现"),
        ]),
        ("xiaomi.camera.080ao1", "1:0000D070", 24)
        | ("xiaomi.camera.c302", "1:0000D070" | "2:0000D070" | "3:0000D070", 24)
        | ("xiaomi.camera.c302o", "1:0000D070", 24)
        | ("xiaomi.camera.c500a", "1:0000D070", 24) => ("camera:0000A01C", "xiaomi-spec", (24, "family-guard", "00007801", 1), &[
            ((1, "long-time-no-human", "00005001", 1), &[((2, "clock-key", "00000002", 1), "string")], "家人守护长时间无人出现"),
        ]),
        ("chuangmi.camera.086ac1", "1:0000D070" | "2:0000D070", 25) => ("camera:0000A01C", "chuangmi-spec", (25, "family-guard", "00007802", 1), &[
            ((1, "long-time-no-human", "00005001", 1), &[((2, "clock-key", "00000002", 1), "string")], "家人守护长时间无人出现"),
        ]),
        ("xiaomi.camera.096ac1", "1:0000D070" | "2:0000D070", 25) => ("camera:0000A01C", "xiaomi-spec", (25, "family-guard", "00007802", 1), &[
            ((1, "long-time-no-human", "00005001", 1), &[((2, "clock-key", "00000002", 1), "string")], "家人守护长时间无人出现"),
        ]),
        ("xiaomi.camera.c302n", "1:0000D070", 26) => ("camera:0000A01C", "xiaomi-spec", (26, "family-guard", "00007801", 1), &[
            ((1, "long-time-no-human", "00005001", 1), &[((2, "clock-key", "00000002", 1), "string")], "家人守护长时间无人出现"),
        ]),
        ("chuangmi.camera.111ac1", "1:0000D070", 26)
        | ("chuangmi.camera.111ae1", "1:0000D070", 26) => ("camera:0000A01C", "chuangmi-spec", (26, "family-guard", "00007805", 1), &[
            ((1, "long-time-no-human", "00005001", 1), &[((2, "clock-key", "00000002", 1), "string")], "家人守护长时间无人出现"),
        ]),
        ("midr.camera.bw400b", "1", 26) => ("camera:0000A01C", "midr-spec", (26, "maix-sdcard", "00007805", 1), &[
            ((4, "sdcard-abnormal", "00005004", 1), &[], "存储卡异常"),
        ]),
        ("chuangmi.camera.086ac1", "1:0000D070" | "2:0000D070", 26) => ("camera:0000A01C", "chuangmi-spec", (26, "other-functions", "00007805", 1), &[
            ((1, "no-human-appear", "00005001", 1), &[((1, "no-human-inteval", "00000001", 1), "uint8")], "无人移动"),
        ]),
        ("chuangmi.camera.081ae2", "1:0000D070" | "2:0000D070", 27) => ("camera:0000A01C", "chuangmi-spec", (27, "family-guard", "00007801", 1), &[
            ((1, "long-time-no-human", "00005001", 1), &[((2, "clock-key", "00000002", 1), "string")], "家人守护长时间无人出现"),
        ]),
        ("xiaomi.camera.091ac1", "1:0000D070", 29) => ("camera:0000A01C", "xiaomi-spec", (29, "family-guard", "00007806", 1), &[
            ((1, "long-time-no-human", "00005001", 1), &[((2, "clock-key", "00000002", 1), "string")], "家人守护长时间无人出现"),
        ]),
        ("xiaomi.camera.090ac1", "1:0000D070", 30) => ("camera:0000A01C", "xiaomi-spec", (30, "family-guard", "00007801", 1), &[
            ((1, "long-time-no-human", "00005001", 1), &[((2, "clock-key", "00000002", 1), "string")], "家人守护长时间无人出现"),
        ]),
        ("chuangmi.camera.081ae2", "2:0000D070", 31) => ("camera:0000A01C", "chuangmi-spec", (31, "other-functions", "00007802", 2), &[
            ((1, "no-human-appear", "00005001", 2), &[((1, "no-human-inteval", "00000001", 2), "uint8")], "无人移动"),
        ]),
        ("xiaomi.camera.pc02", "1:0000D070" | "2:0000D070" | "3:0000D070" | "4:0000D070", 37) => ("camera:0000A01C", "xiaomi-spec", (37, "cloud-model", "00007805", 1), &[
            ((3, "dangerous-behavior", "00005003", 1), &[((1, "identity-id", "00000001", 1), "string")], "检测到儿童危险行为"),
            ((4, "overtime-use-devices", "00005004", 1), &[((1, "identity-id", "00000001", 1), "string")], "使用电子设备超时"),
            ((6, "child-start-sleep", "00005006", 1), &[((1, "identity-id", "00000001", 1), "string")], "儿童入睡"),
            ((7, "child-wake-up", "00005007", 1), &[((1, "identity-id", "00000001", 1), "string")], "儿童醒来"),
            ((8, "oldman-fall", "00005008", 1), &[((1, "identity-id", "00000001", 1), "string")], "检测到老人跌倒"),
            ((9, "oldman-disappear", "00005009", 1), &[((1, "identity-id", "00000001", 1), "string")], "老人长时间未出现"),
            ((10, "pet-destroy", "0000500a", 1), &[], "检测到宠物破坏物品"),
            ((12, "pet-not-eat", "0000500c", 1), &[], "宠物长时间未进食"),
            ((13, "pet-eat-person-food", "0000500d", 1), &[], "宠物吃人类食物"),
            ((14, "pet-toilet-other", "0000500e", 1), &[], "宠物未在指定区域排便"),
            ((15, "oldman-noget-up", "0000500f", 1), &[((1, "identity-id", "00000001", 1), "string")], "老人跌倒后长时间未起"),
        ]),
        ("mmgg.litter_box.lbc1", "1" | "2", 4) => ("cat-litter-box:0000A066", "mmgg-spec", (4, "my-cat-toilet", "00007802", 1), &[
            ((12, "deodorant-expiring", "0000500c", 1), &[], "除臭盒即将到期"),
            ((13, "deodorant-expired", "0000500d", 1), &[], "除臭盒已到期"),
        ]),
        ("chunmi.cooker.js5", "1" | "2", 3) => ("cooker:0000A00B", "chunmi-spec", (3, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((1, "menu-id", "00000001", 1), "string")], "烹饪完成"),
            ((2, "cook-complete", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("chunmi.cooker.c301", "1", 3)
        | ("chunmi.cooker.cmwy3", "1", 3)
        | ("chunmi.cooker.cmwy4", "1", 3)
        | ("chunmi.cooker.eh3", "1" | "2", 3)
        | ("chunmi.cooker.ls1", "1" | "2", 3)
        | ("chunmi.cooker.wy3", "1" | "2" | "3", 3)
        | ("chunmi.cooker.wy4", "1" | "2", 3)
        | ("chunmi.cooker.zwz04", "1", 3) => ("cooker:0000A00B", "chunmi-spec", (3, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((1, "menu-id", "00000001", 1), "uint32")], "烹饪完成"),
            ((2, "cook-complete", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("xiaomi.cooker.cmjs5", "1:0000D06B", 3) => ("cooker:0000A00B", "xiaomi-spec", (3, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((1, "menu-id", "00000001", 1), "string")], "烹饪完成"),
            ((2, "cook-complete", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("chunmi.cooker.r1", "1", 4)
        | ("chunmi.cooker.r2", "1", 4)
        | ("chunmi.cooker.r401", "1", 4)
        | ("chunmi.cooker.tw1", "1", 4)
        | ("chunmi.cooker.ztw02", "1", 4)
        | ("chunmi.cooker.zwz01", "1", 4)
        | ("chunmi.cooker.zwz02", "1", 4) => ("cooker:0000A00B", "chunmi-spec", (4, "custom", "00007801", 1), &[
            ((4, "cook-finish", "00005004", 1), &[], "烹饪完成"),
            ((5, "cooking-complete", "00005005", 1), &[], "烹饪完成"),
        ]),
        ("nwt.derh.312en", "1", 7)
        | ("nwt.derh.330ef", "1", 7) => ("dehumidifier:0000A02D", "nwt-spec", (7, "event-service", "00007801", 1), &[
            ((7, "filter-clean", "00005007", 1), &[], "滤芯需清洗"),
        ]),
        ("viomi.dishwasher.m03", "1" | "2", 7) => ("dishwasher:0000A034", "viomi-spec", (7, "custom-dishwasher", "00007801", 1), &[
            ((1, "wash-end", "00005001", 1), &[((1, "power-consumption", "00000001", 1), "float"), ((2, "water-consumption", "00000002", 1), "float")], "洗涤完成"),
        ]),
        ("qmdq88.dishwasher.n116", "1" | "2", 7)
        | ("qmdq88.dishwasher.p116", "1" | "2", 7) => ("dishwasher:0000A034", "qmdq88-spec", (7, "reserve", "00007801", 1), &[
            ((2, "door-open-longtime", "00005002", 1), &[], "门长时间未关"),
        ]),
        ("xiaomi.dishwasher.p116", "1", 7) => ("dishwasher:0000A034", "xiaomi-spec", (7, "reserve", "00007801", 1), &[
            ((2, "door-open-longtime", "00005002", 1), &[], "门长时间未关"),
        ]),
        ("xiaomi.dishwasher.v02", "2", 7)
        | ("xiaomi.dishwasher.v03", "2", 7) => ("dishwasher:0000A034", "xiaomi-spec", (7, "reserve", "00007801", 1), &[
            ((2, "wash-end", "00005002", 2), &[], "洗涤完成"),
        ]),
        ("viomi.dishwasher.m03", "1" | "2", 8) => ("dishwasher:0000A034", "viomi-spec", (8, "magnet-sensor", "00007802", 1), &[
            ((1, "door-not-closed", "00005001", 1), &[], "门长时间未关"),
        ]),
        ("chuangmi.door.515a01", "1", 6) => ("door:0000A041", "chuangmi-spec", (6, "settings", "00007801", 1), &[
            ((1, "doorbell-press", "00005001", 1), &[], "有人按响门铃"),
        ]),
        ("chuangmi.door.518a01", "1" | "2", 6) => ("door:0000A041", "chuangmi-spec", (6, "settings", "00007801", 1), &[
            ((1, "doorbell-press", "00005001", 1), &[], "有人按响门铃"),
            ((2, "someone-stays", "00005002", 1), &[], "有人逗留"),
        ]),
        ("chuangmi.door.515a01", "2" | "3" | "4", 6) => ("door:0000A041", "chuangmi-spec", (6, "settings", "00007801", 1), &[
            ((1, "doorbell-press", "00005001", 1), &[], "有人按响门铃"),
            ((2, "someone-stays", "00005002", 2), &[], "有人逗留"),
        ]),
        ("miot.door.04213", "1", 7) => ("door:0000A041", "miot-spec", (7, "battery", "00007801", 1), &[
            ((1, "low-battery", "00005001", 1), &[], "设备报告低电量"),
        ]),
        ("hjhr.blanket.hrs51", "1", 5) => ("electric-blanket:0000A069", "hjhr-spec", (5, "special-reminder", "00007804", 1), &[
            ((1, "water-hortage", "00005001", 1), &[], "缺水"),
            ((3, "over-temperature", "00005003", 1), &[], "温度过高"),
        ]),
        ("ymt.flowerpot.sp", "1", 5)
        | ("ymt.flowerpot.v1", "1" | "2", 5)
        | ("ymt.flowerpot.v3", "1", 5) => ("flowerpot:0000A047", "ymt-spec", (5, "othersetting", "00007803", 1), &[
            ((1, "watershortage", "00005001", 1), &[], "缺水"),
            ((11, "waterlow", "0000500b", 1), &[], "水量不足"),
        ]),
        ("viomi.fridge.u55", "1", 8) => ("fridge:0000A00F", "viomi-spec", (8, "funtion", "00007803", 1), &[
            ((6, "filter-will-expired", "00005006", 1), &[], "滤芯即将到期"),
            ((7, "filter-has-expired", "00005007", 1), &[], "滤芯已过期"),
        ]),
        ("viomi.fridge.x21", "1", 8) => ("fridge:0000A00F", "viomi-spec", (8, "info", "00007804", 1), &[
            ((2, "filter-will-expired", "00005002", 1), &[], "滤芯即将到期"),
            ((3, "filter-has-expired", "00005001", 1), &[], "滤芯已过期"),
        ]),
        ("viomi.fridge.b3", "1", 8)
        | ("viomi.fridge.b4", "1", 8)
        | ("viomi.fridge.b5", "1", 8)
        | ("viomi.fridge.u26", "1", 8)
        | ("viomi.fridge.u28", "1", 8)
        | ("viomi.fridge.u29", "1", 8)
        | ("viomi.fridge.u30", "1", 8)
        | ("viomi.fridge.u31", "1", 8)
        | ("viomi.fridge.u34", "1", 8)
        | ("viomi.fridge.u36", "1", 8)
        | ("viomi.fridge.u37", "1", 8)
        | ("viomi.fridge.u38", "1", 8)
        | ("viomi.fridge.u39", "1", 8)
        | ("viomi.fridge.u40", "1", 8)
        | ("viomi.fridge.u44", "1", 8)
        | ("viomi.fridge.u45", "1", 8)
        | ("viomi.fridge.u47", "1", 8)
        | ("viomi.fridge.u49", "1", 8)
        | ("viomi.fridge.u50", "1", 8)
        | ("viomi.fridge.u51", "1", 8)
        | ("viomi.fridge.x13", "1", 8)
        | ("viomi.fridge.x14", "1", 8)
        | ("viomi.fridge.x15", "1", 8)
        | ("viomi.fridge.x17", "1", 8)
        | ("viomi.fridge.x19", "1", 8)
        | ("viomi.fridge.x20", "1", 8)
        | ("viomi.fridge.x22", "1", 8)
        | ("viomi.fridge.x23", "1", 8)
        | ("viomi.fridge.x24", "1", 8)
        | ("viomi.fridge.x25", "1", 8)
        | ("viomi.fridge.x26", "1", 8)
        | ("viomi.fridge.x28", "1", 8)
        | ("viomi.fridge.x29", "1", 8)
        | ("viomi.fridge.x35", "1", 8)
        | ("viomi.fridge.x37", "1", 8)
        | ("viomi.fridge.x38", "1", 8)
        | ("viomi.fridge.x44", "1", 8) => ("fridge:0000A00F", "viomi-spec", (8, "info", "00007804", 1), &[
            ((2, "filter-will-expired", "00005002", 1), &[], "滤芯即将到期"),
            ((3, "filter-has-expired", "00005003", 1), &[], "滤芯已过期"),
        ]),
        ("midjd.fridge.bf132", "2:0000D01E" | "3:0000D01E", 13)
        | ("midjd.fridge.bs472", "2:0000D01E" | "3:0000D01E", 13) => ("fridge:0000A00F", "midjd-spec", (13, "custom-service", "00007803", 1), &[
            ((3, "poweroff--reminder", "00005001", 2), &[], "断电提醒"),
        ]),
        ("midjd.fridge.bf13s", "3:0000D01E" | "4:0000D01E", 13)
        | ("midjd.fridge.bf14s", "3:0000D01E" | "4:0000D01E", 13)
        | ("midjd.fridge.bs47s", "3:0000D01E" | "4:0000D01E", 13)
        | ("midjd.fridge.bs48s", "3:0000D01E" | "4:0000D01E", 13) => ("fridge:0000A00F", "midjd-spec", (13, "custom-service", "00007803", 1), &[
            ((3, "poweroff--reminder", "00005001", 3), &[], "断电提醒"),
        ]),
        ("midjd.fridge.bs52s1", "3:0000D01E", 13) => ("fridge:0000A00F", "midjd-spec", (13, "custom-service", "00007803", 1), &[
            ((3, "poweroff--reminder", "00005003", 3), &[], "断电提醒"),
        ]),
        ("midjd.fridge.bf52s", "4:0000D01E", 13) => ("fridge:0000A00F", "midjd-spec", (13, "custom-service", "00007803", 1), &[
            ((3, "poweroff--reminder", "00005003", 4), &[], "断电提醒"),
        ]),
        ("viomi.health_pot.c2", "1", 4) => ("health-pot:0000A051", "viomi-spec", (4, "appointment", "00007802", 1), &[
            ((1, "cooking-finished", "00005001", 1), &[], "烹饪完成"),
        ]),
        ("chunmi.health_pot.a1", "1" | "2" | "3", 5)
        | ("chunmi.health_pot.cmpa1", "1", 5) => ("health-pot:0000A051", "chunmi-spec", (5, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((20, "cook-finish-menu-id", "00000014", 1), "string")], "烹饪完成"),
            ((2, "cook-completed", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("chunmi.health_pot.zwza1", "1", 5) => ("health-pot:0000A051", "chunmi-spec", (5, "custom", "00007803", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((20, "cook-finish-menu-id", "00000014", 1), "string")], "烹饪完成"),
            ((2, "cook-completed", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("viomi.hood.c30", "1", 3) => ("hood:0000A01B", "viomi-spec", (3, "hood-ext", "00007801", 1), &[
            ((2, "auto-clean-remind", "00005002", 1), &[], "自动清洁提醒"),
        ]),
        ("yunmi.hood.c48", "1", 7) => ("hood:0000A01B", "yunmi-spec", (7, "stove", "00007801", 1), &[
            ((1, "overtim-not-shutdown", "00005001", 1), &[], "超时未关火"),
        ]),
        ("viomi.hood.c33", "1", 7)
        | ("viomi.hood.c36", "1", 7)
        | ("viomi.hood.c37", "1", 7)
        | ("viomi.hood.c39", "1", 7)
        | ("viomi.hood.c41", "1", 7)
        | ("viomi.hood.c42", "1", 7)
        | ("viomi.hood.c43", "1", 7)
        | ("viomi.hood.c44", "1", 7)
        | ("viomi.hood.c47", "1", 7) => ("hood:0000A01B", "viomi-spec", (7, "stove", "00007802", 1), &[
            ((1, "overtim-not-shutdown", "00005001", 1), &[], "超时未关火"),
        ]),
        ("yunmi.hood.c49", "1", 7)
        | ("yunmi.hood.c52", "1", 7) => ("hood:0000A01B", "yunmi-spec", (7, "stove", "00007803", 1), &[
            ((1, "overtim-not-shutdown", "00005001", 1), &[], "超时未关火"),
        ]),
        ("viomi.hood.a11", "1", 8)
        | ("viomi.hood.a12", "1", 8)
        | ("viomi.hood.c13", "1", 8)
        | ("viomi.hood.c14", "1", 8)
        | ("viomi.hood.c15", "1", 8)
        | ("viomi.hood.c16", "1", 8)
        | ("viomi.hood.c17", "1", 8)
        | ("viomi.hood.c19", "1", 8)
        | ("viomi.hood.c21", "1", 8)
        | ("viomi.hood.c24", "1" | "2", 8)
        | ("viomi.hood.c25", "1", 8)
        | ("viomi.hood.c26", "1", 8)
        | ("viomi.hood.c28", "1", 8)
        | ("viomi.hood.c29", "1", 8)
        | ("viomi.hood.c3", "1", 8)
        | ("viomi.hood.c35", "1", 8)
        | ("viomi.hood.c4", "1", 8)
        | ("viomi.hood.c5", "1", 8)
        | ("viomi.hood.c7", "1", 8)
        | ("viomi.hood.c8", "1", 8)
        | ("viomi.hood.h5", "1", 8) => ("hood:0000A01B", "viomi-spec", (8, "stove", "00007802", 1), &[
            ((1, "battery-life-low", "00005001", 1), &[], "灶具电量低"),
        ]),
        ("viomi.hood.v11", "2", 8) => ("hood:0000A01B", "viomi-spec", (8, "stove-advanced-func", "00007801", 2), &[
            ((1, "dry-burning-remine", "00005001", 2), &[], "干烧提醒"),
        ]),
        ("xiaomi.hood.ympqs1", "2", 8)
        | ("xiaomi.hood.ymv11", "2", 8)
        | ("xiaomi.hood.ymv8", "2", 8)
        | ("xiaomi.hood.ymv9", "2" | "3" | "4", 8) => ("hood:0000A01B", "xiaomi-spec", (8, "stove-advanced-func", "00007801", 2), &[
            ((1, "dry-burning-remine", "00005001", 2), &[], "干烧提醒"),
        ]),
        ("xiaomi.hood.ymv5", "3", 8) => ("hood:0000A01B", "xiaomi-spec", (8, "stove-advanced-func", "00007801", 3), &[
            ((1, "dry-burning-remine", "00005001", 3), &[], "干烧提醒"),
        ]),
        ("viomi.hood.c13", "1", 9)
        | ("viomi.hood.c14", "1", 9)
        | ("viomi.hood.c15", "1", 9)
        | ("viomi.hood.c16", "1", 9)
        | ("viomi.hood.c17", "1", 9)
        | ("viomi.hood.c21", "1", 9)
        | ("viomi.hood.c24", "1" | "2", 9)
        | ("viomi.hood.c25", "1", 9)
        | ("viomi.hood.c26", "1", 9)
        | ("viomi.hood.c28", "1", 9)
        | ("viomi.hood.c29", "1", 9)
        | ("viomi.hood.c35", "1", 9) => ("hood:0000A01B", "viomi-spec", (9, "function", "00007803", 1), &[
            ((3, "auto-clean-remind", "00005003", 1), &[], "自动清洁提醒"),
        ]),
        ("xiaomi.hood.ym1d", "1" | "2", 10)
        | ("xiaomi.hood.ym2d", "1" | "2", 10)
        | ("xiaomi.hood.ym3c", "1" | "2", 10)
        | ("xiaomi.hood.ym9a", "1" | "2" | "3", 10)
        | ("xiaomi.hood.ymv12", "1" | "2" | "3", 10) => ("hood:0000A01B", "xiaomi-spec", (10, "stove-advanced-func", "00007801", 1), &[
            ((1, "dry-burning-remine", "00005001", 1), &[], "干烧提醒"),
        ]),
        ("viomi.hood.c30", "1", 12) => ("hood:0000A01B", "viomi-spec", (12, "hood-factory", "00007806", 1), &[
            ((2, "auto-clean-remind", "00005002", 1), &[], "自动清洁提醒"),
        ]),
        ("viomi.hood.v12", "3", 12) => ("hood:0000A01B", "viomi-spec", (12, "stove-advanced-func", "00007804", 3), &[
            ((1, "dry-burning-remine", "00005001", 3), &[], "干烧提醒"),
        ]),
        ("xiaomi.humidifier.ha2", "1:0000D061", 9) => ("humidifier:0000A00E", "xiaomi-spec", (9, "private", "00007801", 1), &[
            ((3, "hepa-exhausted", "00005001", 1), &[], "HEPA滤芯耗尽"),
            ((4, "wetcurtain-exhausted", "00005002", 1), &[], "湿帘耗尽"),
            ((6, "motor-error", "00005004", 1), &[], "电机故障"),
        ]),
        ("xiaomi.humidifier.ha1", "1" | "2" | "3", 9) => ("humidifier:0000A00E", "xiaomi-spec", (9, "private", "00007801", 1), &[
            ((3, "hepa-exhausted", "00005003", 1), &[], "HEPA滤芯耗尽"),
            ((4, "wetcurtain-exhausted", "00005004", 1), &[], "湿帘耗尽"),
            ((6, "motor-error", "00005002", 1), &[], "电机故障"),
        ]),
        ("xiaomi.humidifier.hb2", "1:0000D061", 9) => ("humidifier:0000A00E", "xiaomi-spec", (9, "private", "00007801", 1), &[
            ((3, "hepa-exhausted", "00005003", 1), &[], "HEPA滤芯耗尽"),
            ((4, "wetcurtain-exhausted", "00005004", 1), &[], "湿帘耗尽"),
            ((6, "motor-error", "00005006", 1), &[], "电机故障"),
        ]),
        ("zhimi.humidifier.ca7", "1:0000D061", 10) => ("humidifier:0000A00E", "zhimi-spec", (10, "other", "00007801", 1), &[
            ((4, "low-water-level", "00005004", 1), &[], "缺水"),
        ]),
        ("chunmi.ihcooker.lft01", "1", 3)
        | ("chunmi.ihcooker.v1joy", "1", 3)
        | ("chunmi.ihcooker.v1tk", "1", 3)
        | ("chunmi.ihcooker.v2", "1" | "2" | "3", 3)
        | ("chunmi.ihcooker.v2tk", "1", 3)
        | ("chunmi.ihcooker.zwz03", "1", 3) => ("induction-cooker:0000A033", "chunmi-spec", (3, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((25, "menu-id", "00000019", 1), "string")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("chunmi.ihcooker.cb", "1", 3)
        | ("chunmi.ihcooker.cbhw", "1", 3)
        | ("chunmi.ihcooker.slim", "1", 3)
        | ("chunmi.ihcooker.tkcbeu", "1" | "2", 3)
        | ("chunmi.ihcooker.tkcbjp", "1", 3) => ("induction-cooker:0000A033", "chunmi-spec", (3, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((26, "menu-id", "00000019", 1), "string")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("xiaomi.ihcooker.cmg28", "1" | "2" | "3", 3) => ("induction-cooker:0000A033", "xiaomi-spec", (3, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((26, "menu-id", "00000019", 1), "string")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("chunmi.i_stove.p1", "1", 11)
        | ("chunmi.i_stove.s1", "1" | "2", 11)
        | ("chunmi.i_stove.s1y", "1" | "2", 11)
        | ("chunmi.i_stove.x1", "1", 11) => ("integrated-stove:0000A056", "chunmi-spec", (11, "self", "00007802", 1), &[
            ((2, "clean-finish", "00005002", 1), &[], "清洁完成"),
            ((3, "time-to-clean", "00005003", 1), &[], "需要清洁"),
            ((6, "cookfinish-oven", "00005006", 1), &[((19, "oven-menu", "00000013", 1), "string")], "烤箱烹饪完成"),
            ((9, "cookcomplete-oven", "00005009", 1), &[], "烤箱烹饪完成"),
        ]),
        ("chunmi.juicer.jym1", "1", 3)
        | ("chunmi.juicer.jym2", "1", 3)
        | ("chunmi.juicer.jym3", "1", 3)
        | ("chunmi.juicer.jym4", "1", 3)
        | ("chunmi.juicer.mx1", "1", 3)
        | ("chunmi.juicer.twa1", "1", 3)
        | ("chunmi.juicer.uka1", "1", 3) => ("juicer:0000A04D", "chunmi-spec", (3, "customize", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((25, "menu-id", "00000019", 1), "string")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("chunmi.juicer.mx1", "2", 3) => ("juicer:0000A04D", "chunmi-spec", (3, "customize", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((25, "menu-id", "00000019", 1), "string")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
            ((14, "clean-finish", "0000500e", 2), &[], "清洁完成"),
            ((15, "cleaning-complete", "0000500f", 2), &[], "清洁完成"),
        ]),
        ("pinlo.juicer.pbj", "1", 3)
        | ("pinlo.juicer.pbjs1", "1", 3) => ("juicer:0000A04D", "pinlo-spec", (3, "multifunction-cook", "00007801", 1), &[
            ((1, "cooking-finished", "00005001", 1), &[], "烹饪完成"),
            ((2, "warm-finished", "00005002", 1), &[], "保温结束"),
        ]),
        ("xiaomi.kettle.v20", "1", 3)
        | ("xiaomi.kettle.ym3pro", "1", 3) => ("kettle:0000A009", "xiaomi-spec", (3, "function", "00007801", 1), &[
            ((6, "boiling-complete", "00005006", 1), &[], "烧水完成"),
            ((7, "keep-warm-complete", "00005007", 1), &[], "达到设定水温"),
        ]),
        ("xiaomi.kettle.v21", "1", 3)
        | ("yunmi.kettle.v19", "1" | "2", 3) => ("kettle:0000A009", "yunmi-spec", (3, "function", "00007801", 1), &[
            ((6, "boiling-complete", "00005006", 1), &[], "烧水完成"),
            ((7, "keep-warm-complete", "00005007", 1), &[], "达到设定水温"),
        ]),
        ("haman.lock.mxb6h", "1" | "2", 6) => ("lock:0000A038", "haman-spec", (6, "settings", "00007801", 1), &[
            ((5, "people-passby-report", "00005002", 1), &[], "有人经过"),
            ((6, "people-staed-report", "00005003", 1), &[], "有人逗留"),
        ]),
        ("jhm888.lock.dm35", "1" | "2", 6) => ("lock:0000A038", "jhm888-spec", (6, "settings", "00007801", 1), &[
            ((5, "people-passby-report", "00005002", 1), &[], "有人经过"),
            ((6, "people-staed-report", "00005003", 1), &[], "有人逗留"),
        ]),
        ("kl2019.lock.f07", "1", 6)
        | ("kl2019.lock.x10g", "1", 6) => ("lock:0000A038", "kl2019-spec", (6, "settings", "00007801", 1), &[
            ((5, "people-passby-report", "00005002", 1), &[], "有人经过"),
            ((6, "people-staed-report", "00005003", 1), &[], "有人逗留"),
        ]),
        ("lkd001.lock.lkd16", "1", 6) => ("lock:0000A038", "lkd001-spec", (6, "settings", "00007801", 1), &[
            ((5, "people-passby-report", "00005002", 1), &[], "有人经过"),
            ((6, "people-staed-report", "00005003", 1), &[], "有人逗留"),
        ]),
        ("mexin.lock.dz268", "1", 6) => ("lock:0000A038", "mexin-spec", (6, "settings", "00007801", 1), &[
            ((5, "people-passby-report", "00005002", 1), &[], "有人经过"),
            ((6, "people-state-report", "00005003", 1), &[], "有人逗留"),
        ]),
        ("seeyes.lock.138mbh", "1" | "2", 6) => ("lock:0000A038", "seeyes-spec", (6, "settings", "00007801", 1), &[
            ((5, "people-passby-report", "00005002", 1), &[], "有人经过"),
            ((6, "people-staed-report", "00005003", 1), &[], "有人逗留"),
        ]),
        ("simto.lock.xq3zrm", "1", 6) => ("lock:0000A038", "simto-spec", (6, "settings", "00007801", 1), &[
            ((5, "people-passby-report", "00005002", 1), &[], "有人经过"),
            ((6, "people-staed-report", "00005003", 1), &[], "有人逗留"),
        ]),
        ("sjdoor.lock.sfa1", "1", 6)
        | ("sjdoor.lock.sqa2", "1", 6)
        | ("sjdoor.lock.sqq2", "1", 6) => ("lock:0000A038", "sjdoor-spec", (6, "settings", "00007801", 1), &[
            ((5, "people-passby-report", "00005002", 1), &[], "有人经过"),
            ((6, "people-staed-report", "00005003", 1), &[], "有人逗留"),
        ]),
        ("ydhome.lock.lkd10", "1", 6)
        | ("ydhome.lock.lkd15", "1", 6) => ("lock:0000A038", "ydhome-spec", (6, "settings", "00007801", 1), &[
            ((5, "people-passby-report", "00005002", 1), &[], "有人经过"),
            ((6, "people-staed-report", "00005003", 1), &[], "有人逗留"),
        ]),
        ("ydlock.lock.q67max", "1", 6)
        | ("ydlock.lock.q69max", "1", 6) => ("lock:0000A038", "ydlock-spec", (6, "settings", "00007801", 1), &[
            ((5, "people-passby-report", "00005002", 1), &[], "有人经过"),
            ((6, "people-state-report", "00005003", 1), &[], "有人逗留"),
        ]),
        ("ynsur.lock.m1pro", "1", 6)
        | ("ynsur.lock.v12m", "1" | "2" | "3", 6) => ("lock:0000A038", "ynsur-spec", (6, "settings", "00007803", 1), &[
            ((5, "people-passby-report", "00005005", 1), &[], "有人经过"),
            ((6, "people-staed-report", "00005006", 1), &[], "有人逗留"),
        ]),
        ("chuangmi.lock.530ac2", "1" | "2" | "3" | "4", 7) => ("lock:0000A038", "chuangmi-spec", (7, "notification-manager", "00007801", 1), &[
            ((1, "people-passby-report", "00005001", 1), &[], "有人经过"),
            ((2, "people-stayed-report", "00005002", 1), &[], "有人逗留"),
        ]),
        ("xiaomi.lock.m30fa", "1", 10)
        | ("xiaomi.lock.m30max", "1" | "2", 10) => ("lock:0000A038", "xiaomi-spec", (10, "customized-for-wifi", "00007801", 1), &[
            ((1, "child-detection", "00005001", 1), &[((9, "current-time", "00000009", 1), "uint32")], "儿童出门"),
            ((2, "parcel-detection", "00005002", 1), &[((9, "current-time", "00000009", 1), "uint32")], "检测到包裹"),
            ((3, "parcel-move", "00005003", 1), &[((9, "current-time", "00000009", 1), "uint32")], "包裹被移动"),
        ]),
        ("xiaomi.lock.b04", "1", 10)
        | ("xiaomi.lock.b04s", "1", 10)
        | ("xiaomi.lock.b04sv", "1", 10)
        | ("xiaomi.lock.g300", "1", 10)
        | ("xiaomi.lock.m30fc", "1" | "2", 10)
        | ("xiaomi.lock.s20", "1" | "2", 10)
        | ("xiaomi.lock.s20pro", "1" | "2", 10) => ("lock:0000A038", "xiaomi-spec", (10, "customized-for-wifi", "00007801", 1), &[
            ((1, "child-detection", "00005001", 1), &[((9, "current-time", "00000009", 1), "uint32")], "儿童出门"),
            ((2, "parcel-detection", "00005002", 1), &[((9, "current-time", "00000009", 1), "uint32")], "检测到包裹"),
            ((3, "parcel-move", "00005003", 1), &[((9, "current-time", "00000009", 1), "uint32")], "包裹被移动"),
            ((4, "face-detection", "00005004", 1), &[((9, "current-time", "00000009", 1), "uint32")], "检测到人脸"),
        ]),
        ("loock.lock.fcl201", "1", 11)
        | ("loock.lock.fvl202", "1", 11)
        | ("loock.lock.v2203", "1", 11) => ("lock:0000A038", "loock-spec", (11, "customized-for-wifi", "00007801", 1), &[
            ((1, "someone-left", "00005001", 1), &[], "有人离开"),
        ]),
        ("xiaomi.lock.m40", "1", 23) => ("lock:0000A038", "xiaomi-spec", (23, "ai-insight", "00007801", 1), &[
            ((2, "risky-behavior-alert", "00005002", 1), &[((1, "current-time", "00000001", 1), "uint32")], "检测到危险行为"),
            ((3, "suspicious-loitering", "00005003", 1), &[((1, "current-time", "00000001", 1), "uint32")], "检测到可疑徘徊"),
            ((4, "child-leaving-alert", "00005004", 1), &[((1, "current-time", "00000001", 1), "uint32")], "儿童离开"),
            ((5, "pet-leaving-alert", "00005005", 1), &[((1, "current-time", "00000001", 1), "uint32")], "宠物离开"),
        ]),
        ("xiaomi.lock.m40max", "1" | "2", 24) => ("lock:0000A038", "xiaomi-spec", (24, "ai-insight", "00007801", 1), &[
            ((2, "risky-behavior-alert", "00005002", 1), &[((1, "current-time", "00000001", 1), "uint32")], "检测到危险行为"),
            ((3, "suspicious-loitering", "00005003", 1), &[((1, "current-time", "00000001", 1), "uint32")], "检测到可疑徘徊"),
            ((4, "child-leaving-alert", "00005004", 1), &[((1, "current-time", "00000001", 1), "uint32")], "儿童离开"),
            ((5, "pet-leaving-alert", "00005005", 1), &[((1, "current-time", "00000001", 1), "uint32")], "宠物离开"),
        ]),
        ("chunmi.microwave.cmwb3", "1" | "2", 3)
        | ("chunmi.microwave.cmwk2", "1", 3)
        | ("chunmi.microwave.n20l02", "1", 3) => ("microwave-oven:0000A032", "chunmi-spec", (3, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((14, "menu-id", "0000000e", 1), "uint32")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("xiaomi.microwave.cm20l2", "1" | "2", 3) => ("microwave-oven:0000A032", "xiaomi-spec", (3, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((14, "menu-id", "00000009", 1), "uint32")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("viomi.mop.v2", "1", 6) => ("mopping-machine:0000A064", "viomi-spec", (6, "mopping-ext", "00007802", 1), &[
            ((1, "selfclean-done", "00005001", 1), &[], "自清洁完成"),
        ]),
        ("roidmi.mop.xdj01", "1" | "2", 13)
        | ("roidmi.mop.xdj03", "1", 13) => ("mopping-machine:0000A064", "roidmi-spec", (13, "event-error", "00007804", 1), &[
            ((1, "brush-block-error", "00005001", 1), &[], "滚刷堵转"),
            ((7, "dryover-event", "00005007", 1), &[], "风干完成"),
        ]),
        ("zimi.mosq.v2", "1:0000C81C" | "2:0000C81C", 3) => ("mosquito-dispeller:0000A065", "zimi-spec", (3, "battery", "00007801", 1), &[
            ((1, "low-power", "00005001", 1), &[], "设备报告低电量"),
        ]),
        ("zimi.mosq.v2", "1:0000C81C" | "2:0000C81C", 7) => ("mosquito-dispeller:0000A065", "zimi-spec", (7, "repellent-low", "00007804", 1), &[
            ((1, "low", "00005001", 1), &[], "防蚊片耗尽"),
        ]),
        ("ivtec.plug.v5", "1", 10) => ("outlet:0000A002", "ivtec-spec", (10, "over-use-ele-alert", "00007806", 1), &[
            ((1, "over-day-push", "00005001", 1), &[], "单日用电超额"),
            ((2, "over-month-push", "00005002", 1), &[], "单月用电超额"),
        ]),
        ("xiaomi.plug.04", "1:0000D032", 10) => ("outlet:0000A002", "xiaomi-spec", (10, "over-use-ele-alert", "00007806", 1), &[
            ((1, "over-day-push", "00005001", 1), &[], "单日用电超额"),
            ((2, "over-month-push", "00005002", 1), &[], "单月用电超额"),
        ]),
        ("cuco.plug.v3", "1" | "2", 10) => ("outlet:0000A002", "cuco-spec", (10, "over-use-ele-alert", "00007807", 1), &[
            ((1, "over-day-push", "00005001", 1), &[], "单日用电超额"),
            ((2, "over-month-push", "00005002", 1), &[], "单月用电超额"),
        ]),
        ("chunmi.oven.lite01", "1", 3) => ("oven:0000A04E", "chunmi-spec", (3, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((8, "menu-id", "00000008", 1), "string")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("chunmi.oven.x13", "1", 3) => ("oven:0000A04E", "chunmi-spec", (3, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((12, "menu-id", "0000000c", 1), "string")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
            ((6, "preheat-finish", "00005006", 1), &[], "预热完成"),
            ((7, "preheat-complete", "00005007", 1), &[], "预热完成"),
        ]),
        ("chunmi.oven.x02", "1", 4) => ("oven:0000A04E", "chunmi-spec", (4, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((21, "menu-id", "00000015", 1), "string")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
            ((4, "high-temperature", "00005004", 1), &[], "高温报警"),
        ]),
        ("chunmi.oven.s1", "1" | "2" | "3", 4)
        | ("chunmi.oven.tsx8", "1" | "2", 4) => ("oven:0000A04E", "chunmi-spec", (4, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((33, "menu-id", "00000021", 1), "string")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
            ((7, "preheat-finish", "00005007", 1), &[], "预热完成"),
            ((8, "clean-finish", "00005008", 1), &[], "清洁完成"),
            ((9, "cleaning-complete", "00005009", 1), &[], "清洁完成"),
            ((10, "time-to-clean", "0000500a", 1), &[], "需要清洁"),
            ((12, "preheat-complete", "0000500c", 1), &[], "预热完成"),
        ]),
        ("chunmi.oven.kqz1", "1" | "2", 4) => ("oven:0000A04E", "chunmi-spec", (4, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((33, "menu-id", "00000021", 1), "string")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
            ((7, "preheat-finish", "00005007", 1), &[], "预热完成"),
            ((12, "preheat-complete", "0000500c", 1), &[], "预热完成"),
        ]),
        ("chunmi.oven.p1", "1" | "2", 4) => ("oven:0000A04E", "chunmi-spec", (4, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((33, "menu-id", "00000021", 1), "uint32")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
            ((7, "preheat-finish", "00005007", 1), &[], "预热完成"),
            ((8, "clean-finish", "00005008", 1), &[], "清洁完成"),
            ((9, "cleaning-complete", "00005009", 1), &[], "清洁完成"),
            ((10, "time-to-clean", "0000500a", 1), &[], "需要清洁"),
            ((12, "preheat-complete", "0000500c", 1), &[], "预热完成"),
        ]),
        ("xiaomi.oven.cmtsx8", "1", 4) => ("oven:0000A04E", "xiaomi-spec", (4, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((33, "menu-id", "0000001c", 1), "string")], "烹饪完成"),
            ((2, "cooking-complete", "00005002", 1), &[], "烹饪完成"),
            ((7, "preheat-finish", "00005007", 1), &[], "预热完成"),
            ((8, "clean-finish", "00005008", 1), &[], "清洁完成"),
            ((9, "cleaning-complete", "00005009", 1), &[], "清洁完成"),
            ((10, "time-to-clean", "0000500a", 1), &[], "需要清洁"),
        ]),
        ("chunmi.pre_cooker.dylg5", "1", 5)
        | ("chunmi.pre_cooker.mini1", "1", 5)
        | ("chunmi.pre_cooker.tk5", "1", 5) => ("pressure-cooker:0000A04B", "chunmi-spec", (5, "custom", "00007801", 1), &[
            ((1, "cook-finish", "00005001", 1), &[((7, "menu-id", "00000007", 1), "string")], "烹饪完成"),
            ((2, "cook-complete", "00005002", 1), &[], "烹饪完成"),
        ]),
        ("xiaomi.steriliser.uvs01", "1", 5) => ("sterilizer:0000A04F", "xiaomi-spec", (5, "reservation", "00007801", 1), &[
            ((2, "door-not-closed", "00005002", 1), &[], "门长时间未关"),
        ]),
        ("yateer.airrtc.cm1", "1", 4) => ("thermostat:0000A031", "yateer-spec", (4, "function", "00007801", 1), &[
            ((2, "hight-temp-warning", "00005001", 1), &[], "高温预警"),
            ((3, "low-temp-warning", "00005002", 1), &[], "低温预警"),
        ]),
        ("zhimi.toilet.pa2", "1" | "2", 9)
        | ("zhimi.toilet.pa3", "1", 9)
        | ("zhimi.toilet.ta1", "1", 9) => ("toilet:0000A02E", "zhimi-spec", (9, "function", "00007801", 1), &[
            ((6, "filter-eol-notice", "00005006", 1), &[], "滤芯需要更换"),
        ]),
        ("dreame.vacuum.p2027", "1" | "2", 4)
        | ("dreame.vacuum.p2028", "1" | "2", 4)
        | ("dreame.vacuum.p2028a", "1", 4)
        | ("dreame.vacuum.p2114a", "1", 4)
        | ("dreame.vacuum.p2114o", "1", 4)
        | ("dreame.vacuum.p2140", "1", 4)
        | ("dreame.vacuum.p2140a", "1", 4)
        | ("dreame.vacuum.p2140o", "1", 4)
        | ("dreame.vacuum.p2140p", "1", 4)
        | ("dreame.vacuum.p2140q", "1", 4)
        | ("dreame.vacuum.p2148o", "1", 4)
        | ("dreame.vacuum.p2149o", "1", 4)
        | ("dreame.vacuum.p2150a", "1", 4)
        | ("dreame.vacuum.p2150b", "1", 4)
        | ("dreame.vacuum.p2150o", "1", 4)
        | ("dreame.vacuum.p2187", "1", 4)
        | ("dreame.vacuum.r2104", "1" | "2", 4)
        | ("dreame.vacuum.r2205", "1" | "2", 4)
        | ("dreame.vacuum.r2209", "1", 4)
        | ("dreame.vacuum.r2210", "1", 4)
        | ("dreame.vacuum.r2211o", "1", 4)
        | ("dreame.vacuum.r2215", "1" | "2", 4)
        | ("dreame.vacuum.r2216o", "1", 4)
        | ("dreame.vacuum.r2228", "1", 4)
        | ("dreame.vacuum.r2228o", "1", 4)
        | ("dreame.vacuum.r2228z", "1", 4)
        | ("dreame.vacuum.r2232a", "1", 4)
        | ("dreame.vacuum.r2232c", "1", 4)
        | ("dreame.vacuum.r2233", "1", 4)
        | ("dreame.vacuum.r2235", "1", 4)
        | ("dreame.vacuum.r2246", "1", 4)
        | ("dreame.vacuum.r2247", "1", 4)
        | ("dreame.vacuum.r2251o", "1", 4)
        | ("dreame.vacuum.r2254", "1" | "2" | "3", 4) => ("vacuum:0000A006", "dreame-spec", (4, "vacuum-extend", "00007801", 1), &[
            ((1, "cleanup-completed", "00005001", 1), &[], "清扫完成"),
            ((2, "finish-withwaternox", "00005002", 1), &[], "清扫完成"),
            ((3, "finish-clean", "00005003", 1), &[], "清扫完成"),
        ]),
        ("dreame.vacuum.p2041o", "1", 4) => ("vacuum:0000A006", "dreame-spec", (4, "vacuum-extend", "00007801", 1), &[
            ((1, "cleanup-completed", "00005001", 1), &[((1, "work-mode", "00000001", 1), "int32"), ((2, "cleaning-time", "00000002", 1), "int32"), ((3, "cleaning-area", "00000003", 1), "int32"), ((4, "cleaning-mode", "00000004", 1), "int8"), ((5, "mop-mode", "00000005", 1), "int8"), ((6, "waterbox-status", "00000006", 1), "int8"), ((8, "clean-start-time", "00000008", 1), "string"), ((9, "clean-log-filename", "00000009", 1), "string")], "清扫完成"),
            ((2, "finish-withwaternox", "00005002", 1), &[], "清扫完成"),
            ((3, "finish-clean", "00005003", 1), &[], "清扫完成"),
        ]),
        ("dreame.vacuum.p2041", "1", 4)
        | ("dreame.vacuum.p2156o", "1", 4) => ("vacuum:0000A006", "dreame-spec", (4, "vacuum-extend", "00007801", 1), &[
            ((1, "cleanup-completed", "00005001", 1), &[((1, "work-mode", "00000001", 1), "int32"), ((2, "cleaning-time", "00000002", 1), "int32"), ((3, "cleaning-area", "00000003", 1), "int32"), ((4, "cleaning-mode", "00000004", 1), "int8"), ((8, "clean-start-time", "00000008", 1), "string"), ((9, "clean-log-filename", "00000009", 1), "string")], "清扫完成"),
            ((2, "finish-withwaternox", "00005002", 1), &[], "清扫完成"),
            ((3, "finish-clean", "00005003", 1), &[], "清扫完成"),
        ]),
        ("dreame.vacuum.p2008", "1" | "2", 4) => ("vacuum:0000A006", "dreame-spec", (4, "vacuum-extend", "00007801", 1), &[
            ((1, "cleanup-completed", "00005001", 1), &[((1, "work-mode", "00000001", 1), "int32"), ((2, "cleaning-time", "00000002", 1), "int32"), ((3, "cleaning-area", "00000003", 1), "int32"), ((4, "cleaning-mode", "00000004", 1), "int8"), ((8, "clean-start-time", "00000008", 1), "string"), ((9, "clean-log-filename", "00000009", 1), "string"), ((13, "cleanlog-status", "0000000d", 1), "int8")], "清扫完成"),
            ((2, "finish-withwaternox", "00005002", 1), &[], "清扫完成"),
            ((3, "finish-clean", "00005003", 1), &[], "清扫完成"),
        ]),
        ("dreame.vacuum.p2009", "1" | "2", 4)
        | ("dreame.vacuum.p2029", "1" | "2" | "3", 4)
        | ("dreame.vacuum.p2036", "1", 4)
        | ("dreame.vacuum.p2157", "1", 4)
        | ("dreame.vacuum.p2259", "1", 4) => ("vacuum:0000A006", "dreame-spec", (4, "vacuum-extend", "00007801", 1), &[
            ((1, "cleanup-completed", "00005001", 1), &[((1, "work-mode", "00000001", 1), "int32"), ((2, "cleaning-time", "00000002", 1), "int32"), ((3, "cleaning-area", "00000003", 1), "int32"), ((4, "cleaning-mode", "00000004", 1), "int8"), ((8, "clean-start-time", "00000008", 1), "string"), ((9, "clean-log-filename", "00000009", 1), "string"), ((13, "cleanlog-status", "0000000d", 1), "uint16")], "清扫完成"),
            ((2, "finish-withwaternox", "00005002", 1), &[], "清扫完成"),
            ((3, "finish-clean", "00005003", 1), &[], "清扫完成"),
        ]),
        ("xiaomi.vacuum.c102cn", "1", 4)
        | ("xiaomi.vacuum.c102gl", "1", 4)
        | ("xiaomi.vacuum.d103cn", "1", 4)
        | ("xiaomi.vacuum.d110ch", "1" | "2", 4) => ("vacuum:0000A006", "xiaomi-spec", (4, "vacuum-extend", "00007801", 1), &[
            ((1, "cleanup-completed", "00005001", 1), &[], "清扫完成"),
            ((2, "finish-withwaternox", "00005002", 1), &[], "清扫完成"),
            ((3, "finish-clean", "00005003", 1), &[], "清扫完成"),
        ]),
        ("viomi.vacuum.v12", "1", 4)
        | ("viomi.vacuum.v13", "1" | "2", 4)
        | ("viomi.vacuum.v15", "1", 4)
        | ("viomi.vacuum.v17", "1", 4)
        | ("viomi.vacuum.v18", "1", 4)
        | ("viomi.vacuum.v19", "1" | "2", 4)
        | ("viomi.vacuum.v20", "1", 4)
        | ("viomi.vacuum.v21", "1", 4)
        | ("viomi.vacuum.v22", "1", 4)
        | ("viomi.vacuum.v23", "1" | "2", 4)
        | ("viomi.vacuum.v24", "1", 4)
        | ("viomi.vacuum.v25", "1", 4)
        | ("viomi.vacuum.v27", "1", 4)
        | ("viomi.vacuum.v29", "1", 4)
        | ("viomi.vacuum.v35", "1", 4)
        | ("viomi.vacuum.v36", "1" | "2", 4)
        | ("viomi.vacuum.v37", "1", 4)
        | ("viomi.vacuum.v38", "1" | "2", 4)
        | ("viomi.vacuum.v40", "1" | "2", 4)
        | ("viomi.vacuum.v41", "1", 4)
        | ("viomi.vacuum.v53", "1", 4)
        | ("viomi.vacuum.v56", "1", 4) => ("vacuum:0000A006", "viomi-spec", (4, "viomi-vacuum", "00007801", 1), &[
            ((1, "mop-remind", "00005001", 1), &[], "需要取下拖布"),
            ((3, "low-remind", "00005003", 1), &[], "设备报告低电量"),
        ]),
        ("gdyimu.vacuum.r1", "1", 5)
        | ("gdyimu.vacuum.r1da", "1", 5) => ("vacuum:0000A006", "gdyimu-spec", (5, "custom", "00007801", 1), &[
            ((8, "clean-finish", "00005008", 1), &[], "清扫完成"),
        ]),
        ("chuangmi.vacuum.707b02", "1", 7)
        | ("chuangmi.vacuum.hmi707", "1" | "2", 7) => ("vacuum:0000A006", "chuangmi-spec", (7, "custom", "00007801", 1), &[
            ((8, "clean-finished", "00005008", 1), &[], "清扫完成"),
        ]),
        ("zhimi.vacuum.r5", "1", 7)
        | ("zhimi.vacuum.r5l", "1", 7) => ("vacuum:0000A006", "zhimi-spec", (7, "custom", "00007801", 1), &[
            ((6, "clean-finish", "00005006", 1), &[], "清扫完成"),
        ]),
        ("zhimi.vacuum.w2max", "1", 7) => ("vacuum:0000A006", "zhimi-spec", (7, "custom", "00007801", 1), &[
            ((8, "clean-finished", "00005006", 1), &[], "清扫完成"),
            ((20, "clean-finish", "00005012", 1), &[], "清扫完成"),
        ]),
        ("zhimi.vacuum.l1", "1", 7)
        | ("zhimi.vacuum.xa1", "1", 7)
        | ("zhimi.vacuum.xa2", "1", 7)
        | ("zhimi.vacuum.xa3", "1", 7) => ("vacuum:0000A006", "zhimi-spec", (7, "custom", "00007801", 1), &[
            ((8, "clean-finished", "00005008", 1), &[], "清扫完成"),
        ]),
        ("zhimi.vacuum.wa1", "1" | "2", 7) => ("vacuum:0000A006", "zhimi-spec", (7, "custom", "00007804", 1), &[
            ((6, "clean-finished", "00005006", 1), &[], "清扫完成"),
        ]),
        ("zhimi.vacuum.w2", "1", 7) => ("vacuum:0000A006", "zhimi-spec", (7, "custom", "00007804", 1), &[
            ((8, "clean-finished", "00005006", 1), &[], "清扫完成"),
        ]),
        ("chuangmi.vacuum.719a02", "1" | "2", 7) => ("vacuum:0000A006", "chuangmi-spec", (7, "sweep", "00007801", 1), &[
            ((3, "build-end-lite", "00005003", 1), &[], "建图完成"),
            ((5, "return-fail", "00005005", 1), &[], "回充失败"),
            ((6, "break-return-fail", "00005006", 1), &[], "断点回充失败"),
        ]),
        ("deerma.vacuum.a2403", "1", 7)
        | ("deerma.vacuum.a2404", "1" | "2", 7)
        | ("deerma.vacuum.a2509", "1", 7) => ("vacuum:0000A006", "deerma-spec", (7, "sweep", "00007801", 1), &[
            ((3, "build-end-lite", "00005003", 1), &[], "建图完成"),
            ((5, "return-fail", "00005005", 1), &[], "回充失败"),
            ((6, "break-return-fail", "00005006", 1), &[], "断点回充失败"),
        ]),
        ("ijai.vacuum.v2", "1" | "2", 7)
        | ("ijai.vacuum.v3", "1" | "2", 7) => ("vacuum:0000A006", "ijai-spec", (7, "sweep", "00007801", 1), &[
            ((3, "build-end-lite", "00005003", 1), &[], "建图完成"),
        ]),
        ("ijai.vacuum.v1", "2", 7) => ("vacuum:0000A006", "ijai-spec", (7, "sweep", "00007801", 1), &[
            ((3, "build-end-lite", "00005003", 2), &[], "建图完成"),
        ]),
        ("roidmi.vacuum.v62", "1", 7) => ("vacuum:0000A006", "roidmi-spec", (7, "sweep", "00007801", 1), &[
            ((3, "build-end-lite", "00005003", 1), &[], "建图完成"),
            ((5, "return-fail", "00005005", 1), &[], "回充失败"),
            ((6, "break-return-fail", "00005006", 1), &[], "断点回充失败"),
        ]),
        ("szkj.vacuum.fc01eu", "1", 7)
        | ("szkj.vacuum.mjfc01", "1", 7) => ("vacuum:0000A006", "szkj-spec", (7, "sweep", "00007801", 1), &[
            ((3, "build-end-lite", "00005003", 1), &[], "建图完成"),
        ]),
        ("viomi.vacuum.v45", "1" | "2", 7)
        | ("viomi.vacuum.v49", "1" | "2", 7) => ("vacuum:0000A006", "viomi-spec", (7, "sweep", "00007801", 1), &[
            ((3, "build-end-lite", "00005003", 1), &[], "建图完成"),
            ((5, "return-fail", "00005005", 1), &[], "回充失败"),
            ((6, "break-return-fail", "00005006", 1), &[], "断点回充失败"),
        ]),
        ("ijai.vacuum.v13", "1" | "2", 7)
        | ("ijai.vacuum.v15", "1", 7)
        | ("ijai.vacuum.v17", "1" | "2", 7)
        | ("ijai.vacuum.v18", "1", 7)
        | ("ijai.vacuum.v19", "1", 7) => ("vacuum:0000A006", "ijai-spec", (7, "sweep", "00007803", 1), &[
            ((3, "build-end-lite", "00005003", 1), &[], "建图完成"),
        ]),
        ("ijai.vacuum.v14", "1" | "2", 7) => ("vacuum:0000A006", "ijai-spec", (7, "sweep", "00007803", 1), &[
            ((3, "build-end-lite", "00005003", 1), &[], "建图完成"),
            ((5, "return-fail", "00005005", 1), &[], "回充失败"),
            ((6, "break-return-fail", "00005006", 1), &[], "断点回充失败"),
        ]),
        ("xiaomi.vacuum.b106bk", "1", 7)
        | ("xiaomi.vacuum.b106eu", "1", 7)
        | ("xiaomi.vacuum.c104", "1", 7) => ("vacuum:0000A006", "xiaomi-spec", (7, "sweep", "00007803", 1), &[
            ((3, "build-end-lite", "00005003", 1), &[], "建图完成"),
        ]),
        ("viomi.vacuum.v60", "1", 7)
        | ("xiaomi.vacuum.c101", "1" | "2", 7)
        | ("xiaomi.vacuum.c101eu", "1" | "2", 7)
        | ("xiaomi.vacuum.c103", "1" | "2", 7)
        | ("xiaomi.vacuum.d106gl", "1", 7) => ("vacuum:0000A006", "xiaomi-spec", (7, "sweep", "00007803", 1), &[
            ((3, "build-end-lite", "00005003", 1), &[], "建图完成"),
            ((5, "return-fail", "00005005", 1), &[], "回充失败"),
            ((6, "break-return-fail", "00005006", 1), &[], "断点回充失败"),
        ]),
        ("viomi.vacuum.v11", "1", 7) => ("vacuum:0000A006", "viomi-spec", (7, "viomi-vacuum", "00007804", 1), &[
            ((2, "mop-remind", "00005002", 1), &[], "需要取下拖布"),
        ]),
        ("roidmi.vacuum.v63", "1", 8) => ("vacuum:0000A006", "roidmi-spec", (8, "custom", "00007801", 1), &[
            ((6, "clean-finish", "00005006", 1), &[], "清扫完成"),
        ]),
        ("roidmi.vacuum.r1b", "1" | "2", 8)
        | ("roidmi.vacuum.v60", "1" | "2" | "3", 8) => ("vacuum:0000A006", "roidmi-spec", (8, "custom", "00007801", 1), &[
            ((8, "clean-finished", "00005008", 1), &[], "清扫完成"),
        ]),
        ("roborock.vacuum.a19", "1", 8) => ("vacuum:0000A006", "roborock-spec", (8, "roborock-vacuum", "00007802", 1), &[
            ((2, "consumable-reminder", "00005002", 1), &[((1, "consumable-id", "00000001", 1), "uint8")], "耗材更换提醒"),
            ((6, "clean-completed", "00005006", 1), &[], "清扫完成"),
            ((8, "low-power-back", "00005008", 1), &[], "低电量回充"),
        ]),
        ("roborock.vacuum.a14", "1", 8)
        | ("roborock.vacuum.a15", "1", 8)
        | ("roborock.vacuum.a23", "1", 8) => ("vacuum:0000A006", "roborock-spec", (8, "roborock-vacuum", "00007802", 1), &[
            ((2, "consumable-reminder", "00005002", 1), &[((1, "consumable-id", "00000001", 1), "uint8")], "耗材更换提醒"),
            ((6, "clean-completed", "00005006", 1), &[], "清扫完成"),
            ((8, "low-power-back", "00005008", 1), &[], "低电量回充"),
            ((20, "water-short-reminder", "00005014", 1), &[], "清水不足"),
        ]),
        ("roborock.vacuum.a26", "1", 8)
        | ("roborock.vacuum.a27", "1", 8)
        | ("roborock.vacuum.a29", "1", 8)
        | ("roborock.vacuum.a30", "1", 8)
        | ("roborock.vacuum.a34", "1", 8)
        | ("roborock.vacuum.a37", "1", 8)
        | ("roborock.vacuum.a38", "1", 8)
        | ("roborock.vacuum.a40", "1", 8)
        | ("roborock.vacuum.a46", "1", 8)
        | ("roborock.vacuum.a51", "1", 8)
        | ("roborock.vacuum.a52", "1", 8)
        | ("roborock.vacuum.a62", "1", 8)
        | ("roborock.vacuum.a64", "1", 8)
        | ("roborock.vacuum.a65", "1", 8)
        | ("roborock.vacuum.a66", "1", 8)
        | ("roborock.vacuum.a69", "1", 8)
        | ("roborock.vacuum.a70", "1", 8)
        | ("roborock.vacuum.a72", "1", 8)
        | ("roborock.vacuum.a73", "1", 8)
        | ("roborock.vacuum.a74", "1", 8)
        | ("roborock.vacuum.a75", "1", 8)
        | ("roborock.vacuum.a76", "1", 8) => ("vacuum:0000A006", "roborock-spec", (8, "roborock-vacuum", "00007802", 1), &[
            ((2, "consumable-reminder", "00005002", 1), &[((1, "consumable-id", "00000001", 1), "uint8")], "耗材更换提醒"),
            ((6, "clean-completed", "00005006", 1), &[], "清扫完成"),
            ((8, "low-power-back", "00005008", 1), &[], "低电量回充"),
            ((20, "water-short-reminder", "00005014", 1), &[], "清水不足"),
            ((25, "clean-failed", "00005019", 1), &[], "清扫失败"),
        ]),
        ("dreame.vacuum.ma1808", "1", 18)
        | ("dreame.vacuum.mb1808", "1", 18)
        | ("dreame.vacuum.md1808", "1", 18) => ("vacuum:0000A006", "dreame-spec", (18, "clean", "00000001", 1), &[
            ((1, "finish-clean", "0000000E", 1), &[], "清扫完成"),
            ((2, "finish-with-waterbox", "00005001", 1), &[], "清扫完成"),
            ((3, "clean-without-box", "00005002", 1), &[], "清扫完成"),
        ]),
        ("dreame.vacuum.mc1808", "1", 18) => ("vacuum:0000A006", "dreame-spec", (18, "clean", "00000001", 1), &[
            ((1, "finish-clean", "0000000E", 1), &[((11, "object-name", "00000001", 1), "string"), ((12, "start-time", "0000000c", 1), "string"), ((3, "size", "00000004", 1), "string"), ((2, "time-duration", "00000003", 1), "int32")], "清扫完成"),
            ((2, "finish-with-waterbox", "00005001", 1), &[], "清扫完成"),
            ((3, "clean-without-box", "00005002", 1), &[], "清扫完成"),
        ]),
        ("zhimi.vacuum.ga1", "1", 18) => ("vacuum:0000A006", "zhimi-spec", (18, "event", "0000780b", 1), &[
            ((2, "clean-finish", "00005002", 1), &[], "清扫完成"),
        ]),
        ("dreame.vacuum.ma1808", "1", 19)
        | ("dreame.vacuum.mb1808", "1", 19)
        | ("dreame.vacuum.mc1808", "1", 19)
        | ("dreame.vacuum.md1808", "1", 19) => ("vacuum:0000A006", "dreame-spec", (19, "consumable", "0000000F", 1), &[
            ((1, "warn-sieve", "00000015", 1), &[], "滤网需更换"),
            ((2, "warn-brush-side", "00000016", 1), &[], "边刷需更换"),
            ((3, "warn-brush-main", "00000017", 1), &[], "主刷需更换"),
            ((4, "warn-sensor", "00000018", 1), &[], "传感器需清洁"),
            ((5, "warn-duster", "00000019", 1), &[], "拖布需更换"),
        ]),
        ("madv.cateye.dlowle", "1", 10) => ("video-doorbell:0000A03A", "madv-spec", (10, "madv-doorbell", "00007801", 1), &[
            ((4, "bellvideo-event", "00005004", 1), &[((35, "fileid", "00000023", 1), "string")], "收到视频留言"),
            ((5, "demolition-event", "00005005", 1), &[((35, "fileid", "00000023", 1), "string")], "检测到拆动"),
            ((12, "no-battery", "00005009", 1), &[], "电池耗尽"),
            ((13, "someone-appear", "0000500c", 1), &[((35, "fileid", "00000023", 1), "string")], "门前有人"),
            ((14, "someone-stay", "0000500d", 1), &[((35, "fileid", "00000023", 1), "string")], "有人逗留"),
            ((16, "low-battery", "0000500f", 1), &[], "设备报告低电量"),
            ((18, "doorbell-ring", "0000500e", 1), &[((35, "fileid", "00000023", 1), "string")], "有人按响门铃"),
        ]),
        ("madv.cateye.dlc5jz", "1", 10)
        | ("madv.cateye.mic2jz", "1", 10)
        | ("madv.cateye.miv2jz", "1", 10) => ("video-doorbell:0000A03A", "madv-spec", (10, "madv-doorbell", "00007801", 1), &[
            ((4, "bellvideo-event", "00005004", 1), &[((35, "fileid", "00000023", 1), "string")], "收到视频留言"),
            ((5, "demolition-event", "00005005", 1), &[((35, "fileid", "00000023", 1), "string")], "检测到拆动"),
            ((12, "no-battery", "00005009", 1), &[((35, "fileid", "00000023", 1), "string")], "电池耗尽"),
            ((13, "someone-appear", "0000500c", 1), &[((35, "fileid", "00000023", 1), "string")], "门前有人"),
            ((14, "someone-stay", "0000500d", 1), &[((35, "fileid", "00000023", 1), "string")], "有人逗留"),
            ((16, "low-battery", "0000500f", 1), &[((35, "fileid", "00000023", 1), "string")], "设备报告低电量"),
            ((18, "doorbell-ring", "0000500e", 1), &[((35, "fileid", "00000023", 1), "string")], "有人按响门铃"),
        ]),
        ("madv.cateye.dle3jz", "1", 10)
        | ("madv.cateye.mi2gt", "1", 10)
        | ("madv.cateye.owlg2", "1", 10) => ("video-doorbell:0000A03A", "madv-spec", (10, "madv-doorbell", "00007801", 1), &[
            ((4, "bellvideo-event", "00005004", 1), &[((35, "fileid", "00000023", 1), "string"), ((4, "visitpush-pattern", "00000004", 1), "string")], "收到视频留言"),
            ((5, "demolition-event", "00005005", 1), &[((35, "fileid", "00000023", 1), "string")], "检测到拆动"),
            ((12, "no-battery", "00005009", 1), &[], "电池耗尽"),
            ((13, "someone-appear", "0000500c", 1), &[((35, "fileid", "00000023", 1), "string")], "门前有人"),
            ((14, "someone-stay", "0000500d", 1), &[((35, "fileid", "00000023", 1), "string")], "有人逗留"),
            ((16, "low-battery", "0000500f", 1), &[], "设备报告低电量"),
            ((18, "doorbell-ring", "0000500e", 1), &[((35, "fileid", "00000023", 1), "string")], "有人按响门铃"),
        ]),
        ("madv.cateye.dle4jz", "1", 10)
        | ("madv.cateye.mi3iot", "1", 10)
        | ("madv.cateye.mi3sg", "1", 10)
        | ("madv.cateye.miowl3", "1", 10)
        | ("madv.cateye.mowl3g", "1", 10) => ("video-doorbell:0000A03A", "madv-spec", (10, "madv-doorbell", "00007801", 1), &[
            ((12, "no-battery", "00005009", 1), &[], "电池耗尽"),
            ((16, "low-battery", "0000500f", 1), &[], "设备报告低电量"),
            ((18, "temp-abnormal", "00005002", 1), &[], "温度异常"),
        ]),
        ("midr.cateye.db400a", "1" | "2" | "3", 13)
        | ("midr.cateye.sd400", "1" | "2" | "3", 13) => ("video-doorbell:0000A03A", "midr-spec", (13, "banya-doorbell", "00007801", 1), &[
            ((1, "low-temperature", "00005001", 1), &[], "温度过低"),
            ((2, "high-temperature", "00005002", 1), &[], "温度过高"),
        ]),
        ("xiaomi.cateye.4pro", "1", 13)
        | ("xiaomi.cateye.qp28", "1", 13) => ("video-doorbell:0000A03A", "xiaomi-spec", (13, "banya-doorbell", "00007801", 1), &[
            ((1, "low-temperature", "00005001", 1), &[], "温度过低"),
            ((2, "high-temperature", "00005002", 1), &[], "温度过高"),
        ]),
        ("mibx2.washer.v1", "1" | "2", 5)
        | ("mibx2.washer.v11", "1", 5)
        | ("mibx2.washer.v11rm", "1", 5)
        | ("mibx2.washer.v15", "1", 5)
        | ("mibx2.washer.v15rm", "1", 5)
        | ("mibx2.washer.v2", "1", 5)
        | ("mibx2.washer.v3", "1", 5) => ("washer:0000A01F", "mibx2-spec", (5, "push", "00007802", 1), &[
            ((23, "wash-finish", "00005017", 1), &[], "洗涤完成"),
        ]),
        ("midjd8.washer.43", "1" | "2" | "3", 7) => ("washer:0000A01F", "midjd8-spec", (7, "laundry-cavity-clean", "00007801", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "卡槽清洁完成"),
        ]),
        ("midjd4.washer.s08", "1", 7)
        | ("midjd4.washer.s131", "1" | "2", 7)
        | ("midjd4.washer.s14", "1" | "2", 7)
        | ("midjd4.washer.s21", "1", 7) => ("washer:0000A01F", "midjd4-spec", (7, "laundry-cavity-clean", "00007802", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "卡槽清洁完成"),
        ]),
        ("mibx5.washer.f05gl", "1" | "2" | "3", 10)
        | ("mibx5.washer.f16gl", "1" | "2", 10) => ("washer:0000A01F", "mibx5-spec", (10, "laundry-cavity-clean", "00007803", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "卡槽清洁完成"),
        ]),
        ("mibx5.washer.37", "1" | "2" | "3", 10)
        | ("mibx5.washer.38", "1" | "2", 10)
        | ("mibx5.washer.f28", "1" | "2" | "3" | "4", 10)
        | ("mibx5.washer.f46", "1", 10)
        | ("mibx5.washer.f67", "1", 10) => ("washer:0000A01F", "mibx5-spec", (10, "laundry-cavity-clean", "00007804", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "卡槽清洁完成"),
        ]),
        ("midjd8.washer.42", "1", 11)
        | ("midjd8.washer.42a", "1" | "2", 11)
        | ("midjd8.washer.45", "1" | "2", 11)
        | ("midjd8.washer.f441", "1", 11) => ("washer:0000A01F", "midjd8-spec", (11, "dryer-channel-clean", "00007804", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "烘道清洁完成"),
        ]),
        ("midjd8.washer.44", "2" | "3", 11) => ("washer:0000A01F", "midjd8-spec", (11, "dryer-channel-clean", "00007804", 2), &[
            ((1, "clean-completed", "00005001", 2), &[], "烘道清洁完成"),
        ]),
        ("mibx5.washer.f25gl", "1", 11)
        | ("mibx5.washer.f26mx", "1", 11)
        | ("mibx5.washer.f29gl", "1", 11) => ("washer:0000A01F", "mibx5-spec", (11, "laundry-cavity-clean", "00007803", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "卡槽清洁完成"),
        ]),
        ("mibx5.washer.f59", "1" | "2", 11)
        | ("mibx5.washer.f83", "1" | "2", 11)
        | ("mibx5.washer.f95", "1", 11)
        | ("mibx5.washer.f96", "1" | "2", 11)
        | ("mibx5.washer.f98", "1", 11)
        | ("mibx5.washer.fa0", "1", 11)
        | ("mibx5.washer.fa1", "1", 11)
        | ("mibx5.washer.v05", "1" | "2" | "3" | "4" | "5", 11)
        | ("mibx5.washer.x06", "1", 11)
        | ("mibx5.washer.x061", "1" | "2", 11)
        | ("mibx5.washer.x13", "1" | "2" | "3" | "4" | "5" | "6", 11)
        | ("mibx5.washer.x15", "1" | "2", 11)
        | ("mibx5.washer.x15d", "1" | "2", 11)
        | ("mibx5.washer.x23d", "1" | "2", 11)
        | ("mibx5.washer.x24", "1" | "2", 11)
        | ("mibx5.washer.x31j", "1", 11) => ("washer:0000A01F", "mibx5-spec", (11, "laundry-cavity-clean", "00007804", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "卡槽清洁完成"),
        ]),
        ("mibx2.washer.x01es", "1", 11)
        | ("mibx2.washer.x01eu", "1" | "2", 11)
        | ("mibx2.washer.x17", "1" | "2", 11)
        | ("mibx2.washer.x20", "1", 11) => ("washer:0000A01F", "mibx2-spec", (11, "laundry-cavity-clean", "00007805", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "卡槽清洁完成"),
        ]),
        ("mibx5.washer.f69", "1", 11)
        | ("mibx5.washer.f691", "1", 11) => ("washer:0000A01F", "mibx5-spec", (11, "laundry-cavity-clean", "00007808", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "卡槽清洁完成"),
        ]),
        ("mibx2.washer.f79", "1" | "2", 11) => ("washer:0000A01F", "mibx2-spec", (11, "laundry-cavity-clean", "00007809", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "卡槽清洁完成"),
        ]),
        ("midjd8.washer.45", "1" | "2", 14) => ("washer:0000A01F", "midjd8-spec", (14, "laundry-cavity-clean", "00007805", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "卡槽清洁完成"),
        ]),
        ("mibx2.washer.v10d", "1", 15)
        | ("mibx2.washer.x11", "1", 15)
        | ("mibx2.washer.x26", "1", 15) => ("washer:0000A01F", "mibx2-spec", (15, "laundry-cavity-clean", "00007805", 1), &[
            ((1, "clean-completed", "00005001", 1), &[], "卡槽清洁完成"),
        ]),
        ("yunmi.ysj.mg12", "1", 4)
        | ("yunmi.ysj.mg7", "1", 4)
        | ("yunmi.ysj.mg8", "1", 4)
        | ("yunmi.ysj.mg9", "1", 4) => ("water-dispenser:0000A0A1", "yunmi-spec", (4, "custom", "00007801", 1), &[
            ((2, "uv-sterilization", "00005002", 1), &[], "UV杀菌完成"),
            ((3, "lack-of-water", "00005003", 1), &[], "缺水"),
        ]),
        ("chunmi.ysj.tsj7", "1", 7) => ("water-dispenser:0000A0A1", "chunmi-spec", (7, "custom", "00007802", 1), &[
            ((2, "filter-exhaust-near", "00005002", 1), &[], "PPC滤芯余量不足"),
            ((3, "filter-exhaust", "00005003", 1), &[], "PPC滤芯耗尽"),
        ]),
        ("chunmi.ysj.tsa1p", "1" | "2" | "3", 7)
        | ("chunmi.ysj.tsj13", "1", 7) => ("water-dispenser:0000A0A1", "chunmi-spec", (7, "custom", "00007802", 1), &[
            ((2, "filter-exhaust-near", "00005002", 1), &[], "PPC滤芯余量不足"),
            ((3, "filter-exhaust", "00005003", 1), &[], "PPC滤芯耗尽"),
            ((6, "ro-exhauset-near", "00005006", 1), &[], "RO滤芯余量不足"),
            ((7, "ro-exhaust", "00005007", 1), &[], "RO滤芯耗尽"),
        ]),
        ("chunmi.ysj.tsj7", "2" | "3", 7) => ("water-dispenser:0000A0A1", "chunmi-spec", (7, "custom", "00007802", 1), &[
            ((2, "filter-exhaust-near", "00005002", 1), &[], "PPC滤芯余量不足"),
            ((3, "filter-exhaust", "00005003", 1), &[], "PPC滤芯耗尽"),
            ((6, "ro-exhaust-near", "00005006", 2), &[], "RO滤芯余量不足"),
            ((7, "ro-exhaust", "00005007", 2), &[], "RO滤芯耗尽"),
        ]),
        ("chunmi.ysj.tsa1", "1" | "2" | "3", 7)
        | ("chunmi.ysj.tsj9", "1" | "2", 7) => ("water-dispenser:0000A0A1", "chunmi-spec", (7, "custom", "00007802", 1), &[
            ((2, "filter-exhaust-near", "00005002", 1), &[], "滤芯余量不足"),
            ((3, "filter-exhaust", "00005003", 1), &[], "滤芯耗尽"),
        ]),
        ("xiaomi.ysj.tsj15", "1", 7) => ("water-dispenser:0000A0A1", "xiaomi-spec", (7, "custom", "00007802", 1), &[
            ((2, "filter-exhaust-near", "00005002", 1), &[], "PPC滤芯余量不足"),
            ((3, "filter-exhaust", "00005003", 1), &[], "PPC滤芯耗尽"),
            ((6, "ro-exhauset-near", "00005006", 1), &[], "RO滤芯余量不足"),
            ((7, "ro-exhaust", "00005007", 1), &[], "RO滤芯耗尽"),
        ]),
        ("yunmi.ysj.x3", "1", 8) => ("water-dispenser:0000A0A1", "yunmi-spec", (8, "water-disp-custom", "00007801", 1), &[
            ((2, "uv-sterilization", "00005002", 1), &[], "UV杀菌完成"),
            ((3, "lack-of-water", "00005003", 1), &[], "缺水"),
        ]),
        ("yunmi.ysj.x12", "1", 9)
        | ("yunmi.ysj.x3", "1", 9)
        | ("yunmi.ysj.x5", "1", 9) => ("water-dispenser:0000A0A1", "yunmi-spec", (9, "filter-custom", "00007802", 1), &[
            ((1, "filter-life-end", "00005001", 1), &[((1, "filter-type", "00000001", 1), "uint8")], "滤芯耗尽"),
            ((2, "filter-life-low", "00005002", 1), &[((1, "filter-type", "00000001", 1), "uint8")], "滤芯余量不足"),
        ]),
        ("yunmi.ysj.x2", "1", 14) => ("water-dispenser:0000A0A1", "yunmi-spec", (14, "filter-notify", "00007804", 1), &[
            ((1, "filter-life-end", "00005001", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯耗尽"),
            ((2, "filter-life-low", "00005002", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯余量不足"),
        ]),
        ("yunmi.ysj.x1", "1", 14) => ("water-dispenser:0000A0A1", "yunmi-spec", (14, "filter-notify", "00007806", 1), &[
            ((1, "filter-life-end", "00005001", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯耗尽"),
            ((2, "filter-life-low", "00005002", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯余量不足"),
        ]),
        ("viomi.waterheater.m1", "1" | "2", 4) => ("water-heater:0000A02A", "viomi-spec", (4, "preheat", "00007802", 1), &[
            ((1, "preheat-finished", "00005001", 1), &[], "预热完成"),
        ]),
        ("xiaomi.waterheater.yms2", "1" | "2", 4) => ("water-heater:0000A02A", "xiaomi-spec", (4, "preheat", "00007802", 1), &[
            ((1, "preheat-finished", "00005001", 1), &[], "预热完成"),
        ]),
        ("zimi.waterheater.h01", "1" | "2", 4) => ("water-heater:0000A02A", "zimi-spec", (4, "preheat", "00007802", 1), &[
            ((1, "preheat-finished", "00005001", 1), &[], "预热完成"),
        ]),
        ("viomi.waterheater.e47", "1", 7)
        | ("viomi.waterheater.e48", "1", 7)
        | ("viomi.waterheater.e49", "1", 7)
        | ("viomi.waterheater.e50", "1", 7)
        | ("yunmi.waterheater.e51", "1", 7) => ("water-heater:0000A02A", "viomi-spec", (7, "disinfect", "00007803", 1), &[
            ((1, "sterilizing-complete", "00005001", 1), &[], "杀菌完成"),
        ]),
        ("viomi.waterheater.e24", "1", 8)
        | ("viomi.waterheater.e25", "1", 8)
        | ("viomi.waterheater.e26", "1", 8)
        | ("viomi.waterheater.e27", "1", 8)
        | ("viomi.waterheater.e28", "1", 8)
        | ("viomi.waterheater.e29", "1", 8)
        | ("viomi.waterheater.e33", "1", 8)
        | ("viomi.waterheater.e38", "1", 8)
        | ("viomi.waterheater.e42", "1", 8)
        | ("viomi.waterheater.e45", "1", 8) => ("water-heater:0000A02A", "viomi-spec", (8, "disinfect", "00007806", 1), &[
            ((1, "disinfect-completed", "00005001", 1), &[], "杀菌完成"),
        ]),
        ("viomi.waterheater.e21", "2", 8)
        | ("viomi.waterheater.e22", "2", 8) => ("water-heater:0000A02A", "viomi-spec", (8, "disinfect", "00007806", 2), &[
            ((1, "disinfect-completed", "00005001", 2), &[], "杀菌完成"),
        ]),
        ("chunmi.waterpuri.600f2", "1" | "2" | "3" | "4", 7)
        | ("chunmi.waterpuri.800f3", "1" | "2" | "3" | "4", 7)
        | ("chunmi.waterpuri.800f3p", "1" | "2" | "3", 7)
        | ("chunmi.waterpuri.qc1200", "1", 7)
        | ("chunmi.waterpuri.qc1600", "1", 7)
        | ("chunmi.waterpuri.tk1200", "1", 7) => ("water-purifier:0000A013", "chunmi-spec", (7, "custom", "00007801", 1), &[
            ((2, "pcb-age-finish", "00005002", 1), &[], "PPC滤芯耗尽"),
            ((3, "ro-age-finish", "00005003", 1), &[], "RO滤芯耗尽"),
            ((4, "hard-error", "00005004", 1), &[], "硬件故障"),
            ((5, "leak-error", "00005005", 1), &[], "漏水报警"),
            ((6, "effluent-long", "00005006", 1), &[], "出水超时"),
            ((7, "pcb-exhaust-near", "00005007", 1), &[], "PPC滤芯余量不足"),
            ((8, "ro-exhaust-near", "00005008", 1), &[], "RO滤芯余量不足"),
        ]),
        ("chunmi.waterpuri.600j6", "1", 7) => ("water-purifier:0000A013", "chunmi-spec", (7, "custom", "00007801", 1), &[
            ((2, "pcb-age-finish", "00005002", 1), &[], "PPC滤芯耗尽"),
            ((3, "ro-age-finish", "00005003", 1), &[], "RO滤芯耗尽"),
            ((4, "hard-error", "00005004", 1), &[], "硬件故障"),
            ((5, "leak-error", "00005005", 1), &[], "漏水报警"),
            ((6, "effluent-long", "00005006", 1), &[], "出水超时"),
            ((7, "pcb-exhaust-near", "00005007", 1), &[], "PPC滤芯余量不足"),
            ((8, "ro-exhaust-near", "00005008", 1), &[], "RO滤芯余量不足"),
            ((15, "low-temperatur-alarm", "0000500f", 1), &[], "低温报警"),
        ]),
        ("chunmi.waterpuri.tkj10", "1", 7) => ("water-purifier:0000A013", "chunmi-spec", (7, "custom", "00007801", 1), &[
            ((2, "pcb-age-finish", "00005002", 1), &[], "PPC滤芯耗尽"),
            ((3, "ro-age-finish", "00005003", 1), &[], "RO滤芯耗尽"),
            ((4, "hard-error", "00005004", 1), &[], "硬件故障"),
            ((5, "leak-error", "00005005", 1), &[], "漏水报警"),
            ((6, "effluent-long", "00005006", 1), &[], "出水超时"),
            ((7, "pcb-exhaust-near", "00005007", 1), &[], "PPC滤芯余量不足"),
            ((8, "ro-exhaust-near", "00005008", 1), &[], "RO滤芯余量不足"),
            ((15, "low-temperatur-alarm", "0000500f", 1), &[], "低温报警"),
            ((16, "high-temp-alarm", "0000500d", 1), &[], "高温报警"),
        ]),
        ("chunmi.waterpuri.600j6", "2" | "3", 7) => ("water-purifier:0000A013", "chunmi-spec", (7, "custom", "00007801", 1), &[
            ((2, "pcb-age-finish", "00005002", 1), &[], "PPC滤芯耗尽"),
            ((3, "ro-age-finish", "00005003", 1), &[], "RO滤芯耗尽"),
            ((4, "hard-error", "00005004", 1), &[], "硬件故障"),
            ((5, "leak-error", "00005005", 1), &[], "漏水报警"),
            ((6, "effluent-long", "00005006", 1), &[], "出水超时"),
            ((7, "pcb-exhaust-near", "00005007", 1), &[], "PPC滤芯余量不足"),
            ((8, "ro-exhaust-near", "00005008", 1), &[], "RO滤芯余量不足"),
            ((15, "low-temperatur-alarm", "0000500f", 1), &[], "低温报警"),
            ((16, "high-temp-alarm", "0000500d", 2), &[], "高温报警"),
        ]),
        ("tokit.waterpuri.tkj1", "1", 7) => ("water-purifier:0000A013", "tokit-spec", (7, "custom", "00007801", 1), &[
            ((2, "pcb-age-finish", "00005002", 1), &[], "PCB滤芯耗尽"),
            ((3, "ro-age-finish", "00005003", 1), &[], "RO滤芯耗尽"),
            ((4, "hard-error", "00005004", 1), &[], "硬件故障"),
            ((5, "leak-error", "00005005", 1), &[], "漏水报警"),
            ((6, "effluent-long", "00005006", 1), &[], "出水超时"),
            ((7, "pcb-exhaust-near", "00005007", 1), &[], "PCB滤芯余量不足"),
            ((8, "ro-exhaust-near", "00005008", 1), &[], "RO滤芯余量不足"),
        ]),
        ("yunmi.waterpuri.s25", "1", 9)
        | ("yunmi.waterpuri.s27", "1", 9)
        | ("yunmi.waterpuri.s28", "1", 9)
        | ("yunmi.waterpuri.s36", "1", 9)
        | ("yunmi.waterpuri.s37", "1", 9)
        | ("yunmi.waterpuri.s38", "1", 9)
        | ("yunmi.waterpuri.s39", "1", 9)
        | ("yunmi.waterpuri.s41", "1", 9)
        | ("yunmi.waterpuri.s43", "1", 9)
        | ("yunmi.waterpuri.s49", "1", 9)
        | ("yunmi.waterpuri.s50", "1", 9)
        | ("yunmi.waterpuri.s55", "1", 9)
        | ("yunmi.waterpuri.s56", "1", 9)
        | ("yunmi.waterpuri.s57", "1", 9)
        | ("yunmi.waterpuri.s58", "1", 9)
        | ("yunmi.waterpuri.s60", "1", 9)
        | ("yunmi.waterpuri.s61", "1", 9)
        | ("yunmi.waterpuri.s62", "1", 9)
        | ("yunmi.waterpuri.s63", "1", 9)
        | ("yunmi.waterpuri.s65", "1", 9)
        | ("yunmi.waterpuri.s66", "1", 9)
        | ("yunmi.waterpuri.s67", "1", 9)
        | ("yunmi.waterpuri.s68", "1", 9)
        | ("yunmi.waterpuri.s71", "1", 9)
        | ("yunmi.waterpuri.s73", "1", 9)
        | ("yunmi.waterpuri.s74", "1", 9)
        | ("yunmi.waterpuri.s77", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s79", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s84", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s85", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s86", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s92", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s93", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s94", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s95", "1:0000D05A", 9) => ("water-purifier:0000A013", "yunmi-spec", (9, "filter-custom", "00007802", 1), &[
            ((1, "filter-life-end", "00005001", 1), &[((1, "filter-type", "00000001", 1), "uint8")], "滤芯耗尽"),
            ((2, "filter-life-low", "00005002", 1), &[((1, "filter-type", "00000001", 1), "uint8")], "滤芯余量不足"),
        ]),
        ("yunmi.waterpuri.s42", "1", 9)
        | ("yunmi.waterpuri.s78", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s80", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s81", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s82", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s83", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s90", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s91", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s96", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s97", "1:0000D05A", 9)
        | ("yunmi.waterpuri.s99", "1:0000D05A", 9) => ("water-purifier:0000A013", "yunmi-spec", (9, "filter-custom", "00007802", 1), &[
            ((1, "filter-life-end", "00005001", 1), &[((1, "filter-type", "00000001", 1), "uint8")], "滤芯耗尽"),
            ((2, "filter-life-low", "00005002", 1), &[((1, "filter-type", "00000001", 1), "uint8")], "滤芯余量不足"),
            ((4, "clean-complete", "00005004", 1), &[], "滤芯冲洗完成"),
        ]),
        ("yunmi.waterpuri.s75", "1:0000D05A", 9) => ("water-purifier:0000A013", "yunmi-spec", (9, "filter-custom", "00007804", 1), &[
            ((1, "filter-life-end", "00005001", 1), &[((1, "filter-type", "00000001", 1), "uint8")], "滤芯耗尽"),
            ((2, "filter-life-low", "00005002", 1), &[((1, "filter-type", "00000001", 1), "uint8")], "滤芯余量不足"),
        ]),
        ("yunmi.waterpuri.x8", "1", 12)
        | ("yunmi.waterpuri.x9", "1", 12) => ("water-purifier:0000A013", "yunmi-spec", (12, "filter-notify", "00007807", 1), &[
            ((1, "filter-life-end", "00005001", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯耗尽"),
            ((2, "filter-life-low", "00005002", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯余量不足"),
        ]),
        ("yunmi.waterpuri.lx21", "1" | "2", 14) => ("water-purifier:0000A013", "yunmi-spec", (14, "filter-notify", "00007804", 1), &[
            ((1, "filter-life-end", "00005001", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯耗尽"),
            ((2, "filter-life-low", "00005002", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯余量不足"),
        ]),
        ("yunmi.waterpuri.lx27", "1" | "2", 14)
        | ("yunmi.waterpuri.lx28", "1", 14)
        | ("yunmi.waterpuri.lx29", "1" | "2", 14)
        | ("yunmi.waterpuri.s29", "1", 14)
        | ("yunmi.waterpuri.s30", "1", 14)
        | ("yunmi.waterpuri.s32", "1", 14)
        | ("yunmi.waterpuri.s33", "1", 14)
        | ("yunmi.waterpuri.s34", "1", 14)
        | ("yunmi.waterpuri.s35", "1", 14) => ("water-purifier:0000A013", "yunmi-spec", (14, "filter-notify", "00007805", 1), &[
            ((1, "filter-life-end", "00005001", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯耗尽"),
            ((2, "filter-life-low", "00005002", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯余量不足"),
        ]),
        ("yunmi.waterpuri.f1", "1", 14)
        | ("yunmi.waterpuri.f2", "1", 14)
        | ("yunmi.waterpuri.f3", "1", 14)
        | ("yunmi.waterpuri.f4", "1", 14)
        | ("yunmi.waterpuri.f5", "1", 14)
        | ("yunmi.waterpuri.f6", "1", 14)
        | ("yunmi.waterpuri.f7", "1", 14)
        | ("yunmi.waterpuri.f8", "1", 14)
        | ("yunmi.waterpuri.s11", "1", 14)
        | ("yunmi.waterpuri.s12", "1", 14)
        | ("yunmi.waterpuri.s14", "1", 14)
        | ("yunmi.waterpuri.s15", "1", 14)
        | ("yunmi.waterpuri.s16", "1", 14)
        | ("yunmi.waterpuri.s17", "1", 14)
        | ("yunmi.waterpuri.s18", "1", 14)
        | ("yunmi.waterpuri.s21", "1", 14)
        | ("yunmi.waterpuri.s23", "1", 14)
        | ("yunmi.waterpuri.s26", "1", 14)
        | ("yunmi.waterpuri.s31", "1", 14) => ("water-purifier:0000A013", "yunmi-spec", (14, "filter-notify", "00007806", 1), &[
            ((1, "filter-life-end", "00005001", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯耗尽"),
            ((2, "filter-life-low", "00005002", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯余量不足"),
        ]),
        ("yunmi.waterpuri.lx14", "1", 14)
        | ("yunmi.waterpuri.lx20", "1", 14)
        | ("yunmi.waterpuri.lx24", "1", 14)
        | ("yunmi.waterpuri.s10", "1", 14)
        | ("yunmi.waterpuri.s19", "1", 14)
        | ("yunmi.waterpuri.s20", "1", 14)
        | ("yunmi.waterpuri.s9", "1", 14)
        | ("yunmi.waterpuri.x10", "1", 14)
        | ("yunmi.waterpuri.x11", "1", 14)
        | ("yunmi.waterpuri.x12", "1", 14)
        | ("yunmi.waterpuri.x13", "1", 14) => ("water-purifier:0000A013", "yunmi-spec", (14, "filter-notify", "00007808", 1), &[
            ((1, "filter-life-end", "00005001", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯耗尽"),
            ((2, "filter-life-low", "00005002", 1), &[((1, "filter-id", "00000001", 1), "uint16")], "滤芯余量不足"),
        ]),
        ("yunmi.w_soften.vs100", "1", 9) => ("water-softener:0000A09D", "yunmi-spec", (9, "filter-custom", "00007802", 1), &[
            ((4, "clean-complete", "00005001", 1), &[], "滤芯冲洗完成"),
        ]),
        _ => return None,
    })
}
