//! Reviewed private MIoT event layouts. Match the device revision AND all
//! wire fields. No inference from UI text or vendor descriptions at runtime.
//! In each signature the order is IID, name, type code and revision.
use super::vendor::Profile;

#[rustfmt::skip]
pub(super) fn lookup(model: &str, revision: &str, siid: u32) -> Option<Profile> {
    Some(match (model, revision, siid) {
        ("viomi.aircondition.y13", "1", 7)
        | ("viomi.aircondition.y14", "1", 7) => ("air-conditioner:0000A004", "viomi-spec", (7, "function", "00007801", 1), &[
            ((1, "filtertest", "00005001", 1), &[], "空调滤网脏堵"),
        ]),
        ("viomi.airc.sd34", "1", 8)
        | ("viomi.airc.sd35", "1", 8)
        | ("viomi.airc.sd36", "1", 8)
        | ("viomi.airc.sd37", "1", 8)
        | ("viomi.aircondition.sd03", "1", 8)
        | ("viomi.aircondition.sd10", "1", 8)
        | ("viomi.aircondition.sd11", "1", 8)
        | ("viomi.aircondition.sd18", "1", 8)
        | ("viomi.aircondition.sd19", "1", 8)
        | ("viomi.aircondition.v28", "1", 8)
        | ("viomi.aircondition.v29", "1", 8)
        | ("viomi.aircondition.v30", "1", 8)
        | ("viomi.aircondition.v31", "1", 8)
        | ("viomi.aircondition.v32", "1", 8)
        | ("viomi.aircondition.v33", "1", 8)
        | ("viomi.aircondition.v34", "1", 8)
        | ("viomi.aircondition.v35", "1", 8)
        | ("viomi.aircondition.v37", "1", 8)
        | ("viomi.aircondition.v38", "1", 8)
        | ("viomi.aircondition.v39", "1", 8)
        | ("viomi.aircondition.v40", "1", 8)
        | ("viomi.aircondition.y10", "1", 8)
        | ("viomi.aircondition.y101", "1", 8)
        | ("viomi.aircondition.y103", "1", 8)
        | ("viomi.aircondition.y11", "1", 8)
        | ("viomi.aircondition.y12", "1", 8)
        | ("viomi.aircondition.y15", "1", 8)
        | ("viomi.aircondition.y25", "1", 8)
        | ("viomi.aircondition.y26", "1", 8)
        | ("viomi.aircondition.y27", "1", 8)
        | ("viomi.aircondition.y28", "1", 8)
        | ("viomi.aircondition.y29", "1", 8)
        | ("viomi.aircondition.y30", "1", 8)
        | ("viomi.aircondition.y31", "1", 8)
        | ("viomi.aircondition.y32", "1", 8)
        | ("viomi.aircondition.y33", "1", 8)
        | ("viomi.aircondition.y34", "1", 8)
        | ("viomi.aircondition.y35", "1", 8)
        | ("viomi.aircondition.y36", "1", 8)
        | ("viomi.aircondition.y37", "1", 8)
        | ("viomi.aircondition.y38", "1", 8)
        | ("viomi.aircondition.y47", "1", 8)
        | ("viomi.aircondition.y48", "1", 8)
        | ("viomi.aircondition.y49", "1", 8)
        | ("viomi.aircondition.y5", "1", 8)
        | ("viomi.aircondition.y50", "1", 8)
        | ("viomi.aircondition.y55", "1", 8)
        | ("viomi.aircondition.y56", "1", 8)
        | ("viomi.aircondition.y57", "1", 8)
        | ("viomi.aircondition.y58", "1", 8)
        | ("viomi.aircondition.y59", "1", 8)
        | ("viomi.aircondition.y6", "1", 8)
        | ("viomi.aircondition.y60", "1", 8)
        | ("viomi.aircondition.y64", "1", 8)
        | ("viomi.aircondition.y65", "1", 8)
        | ("viomi.aircondition.y67", "1", 8)
        | ("viomi.aircondition.y68", "1", 8)
        | ("viomi.aircondition.y69", "1", 8)
        | ("viomi.aircondition.y7", "1", 8)
        | ("viomi.aircondition.y71", "1", 8)
        | ("viomi.aircondition.y72", "1", 8)
        | ("viomi.aircondition.y73", "1", 8)
        | ("viomi.aircondition.y74", "1", 8)
        | ("viomi.aircondition.y78", "1", 8)
        | ("viomi.aircondition.y79", "1", 8)
        | ("viomi.aircondition.y8", "1", 8)
        | ("viomi.aircondition.y80", "1", 8)
        | ("viomi.aircondition.y81", "1", 8)
        | ("viomi.aircondition.y82", "1", 8)
        | ("viomi.aircondition.y83", "1", 8)
        | ("viomi.aircondition.y84", "1", 8)
        | ("viomi.aircondition.y85", "1", 8)
        | ("viomi.aircondition.y86", "1", 8)
        | ("viomi.aircondition.y88", "1", 8)
        | ("viomi.aircondition.y89", "1", 8)
        | ("viomi.aircondition.y9", "1", 8) => ("air-conditioner:0000A004", "viomi-spec", (8, "function", "00007801", 1), &[
            ((1, "filtertest", "00005001", 1), &[], "空调滤网脏堵"),
        ]),
        ("viomi.airc.m1", "1", 8)
        | ("viomi.airc.m2", "1", 8)
        | ("viomi.airc.m3", "1", 8)
        | ("viomi.airc.m4", "1", 8)
        | ("viomi.aircondition.y43", "1", 8)
        | ("viomi.aircondition.y44", "1", 8)
        | ("viomi.aircondition.y66", "1", 8) => ("air-conditioner:0000A004", "viomi-spec", (8, "function", "00007802", 1), &[
            ((1, "filtertest", "00005001", 1), &[], "空调滤网脏堵"),
        ]),
        ("xiaomi.airc.1r06r1", "1" | "2", 9)
        | ("xiaomi.airc.1r07r1", "1" | "2", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((9, "filter-life", "00005002", 1), &[], "新风滤芯脏堵"),
            ((10, "filtertest-air-fresh", "00005003", 1), &[], "新风滤芯脏堵"),
        ]),
        ("xiaomi.airc.1r04r1", "2" | "3", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((9, "filter-life", "00005002", 2), &[], "新风滤芯脏堵"),
            ((10, "filtertest-air-fresh", "00005003", 2), &[], "新风滤芯脏堵"),
        ]),
        ("xiaomi.airc.3rf1r1", "1", 9)
        | ("xiaomi.airc.3rf2r1", "1", 9)
        | ("xiaomi.airc.3rf2r2", "1" | "2", 9)
        | ("xiaomi.airc.arf2kk", "1" | "2", 9)
        | ("xiaomi.airc.arf2r1", "1" | "2", 9)
        | ("xiaomi.airc.arf2r2", "1" | "2" | "3", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((9, "filter-life", "00005003", 1), &[], "新风滤芯脏堵"),
            ((10, "filtertest-air-fresh", "00005005", 1), &[], "新风滤芯脏堵"),
        ]),
        ("xiaomi.airc.arf1r1", "2" | "3" | "4", 9)
        | ("xiaomi.airc.ayyyyy", "2" | "3" | "4", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((9, "filter-life", "00005003", 2), &[], "新风滤芯脏堵"),
            ((10, "filtertest-air-fresh", "00005005", 2), &[], "新风滤芯脏堵"),
        ]),
        ("xiaomi.airc.rr0r00", "1" | "2" | "3" | "4", 9)
        | ("xiaomi.airc.rr4r00", "1", 9)
        | ("xiaomi.airc.rr5r00", "1" | "2" | "3", 9)
        | ("xiaomi.airc.rr7r00", "1", 9)
        | ("xiaomi.airc.rrfr00", "1" | "2" | "3", 9)
        | ("xiaomi.airc.rrhr00", "1", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((9, "filter-life", "00005005", 1), &[], "新风滤芯脏堵"),
            ((10, "filtertest-air-fresh", "00005006", 1), &[], "新风滤芯脏堵"),
            ((32, "pmtwopointfive-error", "00005011", 1), &[], "PM2.5 检测仪通信异常"),
            ((33, "formaldehyde-error", "00005012", 1), &[], "甲醛检测仪通信异常"),
        ]),
        ("xiaomi.airc.h13r00", "1" | "2", 9)
        | ("xiaomi.aircondition.c20", "1" | "2", 9)
        | ("xiaomi.aircondition.c24", "1" | "2", 9)
        | ("xiaomi.aircondition.c25", "1" | "2", 9)
        | ("xiaomi.aircondition.c30", "1", 9)
        | ("xiaomi.aircondition.c35", "1" | "2", 9)
        | ("xiaomi.aircondition.c36", "1", 9)
        | ("xiaomi.aircondition.c37", "1", 9)
        | ("xiaomi.aircondition.m19", "1" | "2", 9)
        | ("xiaomi.aircondition.m28", "1" | "2" | "3" | "4" | "5", 9)
        | ("xiaomi.aircondition.mt0", "1" | "2", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((9, "filter-life", "00005007", 1), &[], "新风滤芯脏堵"),
            ((10, "filtertest-air-fresh", "00005009", 1), &[], "新风滤芯脏堵"),
        ]),
        ("xiaomi.airc.2r08r1", "1" | "2", 9)
        | ("xiaomi.airc.2r09r1", "1" | "2", 9)
        | ("xiaomi.airc.2r19r1", "1" | "2", 9)
        | ("xiaomi.airc.ar06r1", "1" | "2", 9)
        | ("xiaomi.airc.ar07r1", "1" | "2", 9)
        | ("xiaomi.airc.ar08r1", "1" | "2", 9)
        | ("xiaomi.airc.ar09r1", "1" | "2", 9)
        | ("xiaomi.airc.ar13h1", "1" | "2", 9)
        | ("xiaomi.airc.ar14h1", "1" | "2", 9)
        | ("xiaomi.airc.ar19r1", "1" | "2", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((9, "filter-life", "00005009", 1), &[], "新风滤芯脏堵"),
            ((10, "filtertest-air-fresh", "0000500a", 1), &[], "新风滤芯脏堵"),
        ]),
        ("xiaomi.airc.ar04r1", "2" | "3", 9)
        | ("xiaomi.airc.ar05r1", "2" | "3", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((9, "filter-life", "00005009", 2), &[], "新风滤芯脏堵"),
            ((10, "filtertest-air-fresh", "0000500a", 2), &[], "新风滤芯脏堵"),
        ]),
        ("xiaomi.airc.ar02r1", "3" | "4", 9)
        | ("xiaomi.airc.ar03r1", "3" | "4", 9)
        | ("xiaomi.airc.axxxxx", "3", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007801", 1), &[
            ((9, "filter-life", "00005009", 3), &[], "新风滤芯脏堵"),
            ((10, "filtertest-air-fresh", "0000500a", 3), &[], "新风滤芯脏堵"),
        ]),
        ("xiaomi.aircondition.c17", "1" | "2", 9)
        | ("xiaomi.aircondition.c19", "1" | "2", 9)
        | ("xiaomi.aircondition.mt6", "1" | "2" | "3" | "4" | "5" | "6", 9) => ("air-conditioner:0000A004", "xiaomi-spec", (9, "maintenance", "00007802", 1), &[
            ((9, "filter-life", "00005007", 1), &[], "新风滤芯脏堵"),
            ((10, "filtertest-air-fresh", "00005009", 1), &[], "新风滤芯脏堵"),
        ]),
        ("xiaomi.airp.rma4", "1:0000D050", 8) => ("air-purifier:0000A007", "xiaomi-spec", (8, "custom-service", "00007801", 1), &[
            ((1, "fault-motor-stuck", "00005001", 1), &[], "电机卡住"),
        ]),
        ("zhimi.airp.rma2", "1", 8)
        | ("zhimi.airp.rmb3", "1", 8) => ("air-purifier:0000A007", "zhimi-spec", (8, "custom-service", "00007801", 1), &[
            ((1, "fault-motor-stuck", "00005001", 1), &[], "电机卡住"),
        ]),
        ("xiaomi.airp.rmb4", "1:0000D050", 8)
        | ("xiaomi.airp.rmb4m", "1:0000D050", 8) => ("air-purifier:0000A007", "xiaomi-spec", (8, "custom-service", "00007802", 1), &[
            ((1, "fault-motor-stuck", "00005001", 1), &[], "电机卡住"),
        ]),
        ("xiaomi.airp.cpa4", "1" | "2", 9)
        | ("xiaomi.airp.mea1", "1", 9)
        | ("xiaomi.airp.meb1", "1:0000D050", 9)
        | ("xiaomi.airp.meb2", "1:0000D050", 9)
        | ("xiaomi.airp.mp4", "1", 9)
        | ("xiaomi.airp.va2b", "1", 9) => ("air-purifier:0000A007", "xiaomi-spec", (9, "custom-service", "00007801", 1), &[
            ((1, "fault-motor-stuck", "00005001", 1), &[], "电机卡住"),
        ]),
        ("zhimi.airp.cpa4", "1", 9)
        | ("zhimi.airp.ja2", "1", 9)
        | ("zhimi.airp.mb4a", "1", 9)
        | ("zhimi.airp.mb5", "1", 9)
        | ("zhimi.airp.mb5a", "1", 9)
        | ("zhimi.airp.mea1", "1" | "2", 9)
        | ("zhimi.airp.meb1", "1", 9)
        | ("zhimi.airp.mp4", "1", 9)
        | ("zhimi.airp.mp4a", "1", 9)
        | ("zhimi.airp.rma3", "1", 9)
        | ("zhimi.airp.rmb1", "1" | "2", 9)
        | ("zhimi.airp.ua1", "1" | "2" | "3" | "4", 9)
        | ("zhimi.airp.ua1a", "1" | "2" | "3" | "4", 9)
        | ("zhimi.airp.va2", "1", 9)
        | ("zhimi.airp.va2a", "1", 9)
        | ("zhimi.airp.vb4", "1" | "2", 9)
        | ("zhimi.airp.za3", "1", 9)
        | ("zhimi.airpurifier.mb4", "1", 9)
        | ("zhimi.airpurifier.rma1", "1", 9) => ("air-purifier:0000A007", "zhimi-spec", (9, "custom-service", "00007801", 1), &[
            ((1, "fault-motor-stuck", "00005001", 1), &[], "电机卡住"),
        ]),
        ("xiaomi.airp.cpa4m", "1:0000D050", 9) => ("air-purifier:0000A007", "xiaomi-spec", (9, "custom-service", "00007802", 1), &[
            ((1, "fault-motor-stuck", "00005001", 1), &[], "电机卡住"),
        ]),
        ("xiaomi.airp.cpa5", "1:0000D050", 10)
        | ("xiaomi.airp.cpc5", "1:0000D050", 10) => ("air-purifier:0000A007", "xiaomi-spec", (10, "custom-service", "00007801", 1), &[
            ((1, "fault-motor-stuck", "00005001", 1), &[], "电机卡住"),
        ]),
        ("xiaomi.airp.rmb3", "1:0000D050", 11) => ("air-purifier:0000A007", "xiaomi-spec", (11, "custom-service", "00007802", 1), &[
            ((1, "fault-motor-stuck", "00005001", 1), &[], "电机卡住"),
        ]),
        ("zhimi.airp.ua2", "1" | "2" | "3", 13) => ("air-purifier:0000A007", "zhimi-spec", (13, "custom-service", "00007804", 1), &[
            ((1, "fault-motor-stuck", "00005001", 1), &[], "电机卡住"),
        ]),
        ("chuangmi.camera.021e02", "3", 10) => ("camera:0000A01C", "chuangmi-spec", (10, "fav-area", "00007804", 3), &[
            ((1, "fencein", "00005001", 3), &[], "有人进入围栏"),
            ((2, "fenceout", "00005002", 3), &[], "有人离开围栏"),
            ((3, "fencecross", "00005003", 3), &[], "有人穿越围栏"),
            ((4, "boundarycross", "00005004", 3), &[], "检测到越界"),
        ]),
        ("chuangmi.camera.051a01", "1", 12) => ("camera:0000A01C", "chuangmi-spec", (12, "one-key-call", "00007806", 1), &[
            ((1, "key-call", "00005001", 1), &[], "设备按键呼叫"),
            ((2, "phone-call", "00005002", 1), &[], "设备电话呼叫"),
        ]),
        ("chuangmi.camera.086ac1", "1:0000D070" | "2:0000D070", 26) => ("camera:0000A01C", "chuangmi-spec", (26, "other-functions", "00007805", 1), &[
            ((3, "key-call-wx", "00005003", 1), &[], "设备发起微信呼叫"),
        ]),
        ("xiaomi.camera.096ac1", "1:0000D070" | "2:0000D070", 18) => ("camera:0000A01C", "xiaomi-spec", (18, "voip-call", "00007801", 1), &[
            ((4, "voip-call-start", "00005004", 1), &[], "设备音视频呼叫"),
            ((5, "video-message", "00005005", 1), &[], "收到视频留言"),
        ]),
        ("midr.camera.bw400p", "1", 26) => ("camera:0000A01C", "midr-spec", (26, "maix-sdcard", "00007804", 1), &[
            ((1, "high-temp", "00005001", 1), &[], "温度过高"),
            ((2, "low-temp", "00005002", 1), &[], "温度过低"),
            ((3, "hight-voltage", "00005003", 1), &[], "电压过高"),
        ]),
        ("midr.camera.bw400b", "1", 27)
        | ("midr.camera.bw400p", "1", 27) => ("camera:0000A01C", "midr-spec", (27, "maix-battery", "00007806", 1), &[
            ((1, "temperature-low", "00005001", 1), &[], "温度过低"),
            ((2, "temperature-high", "00005002", 1), &[], "温度过高"),
            ((3, "voltage", "00005003", 1), &[], "电压过高"),
        ]),
        ("xiaomi.camera.091ac1", "1:0000D070", 27) => ("camera:0000A01C", "xiaomi-spec", (27, "voip-call", "00007804", 1), &[
            ((3, "voip-call-start", "00005003", 1), &[], "设备音视频呼叫"),
        ]),
        ("chunmi.cooker.c301", "1", 3)
        | ("chunmi.cooker.cmwy3", "1", 3)
        | ("chunmi.cooker.cmwy4", "1", 3)
        | ("chunmi.cooker.eh3", "1" | "2", 3)
        | ("chunmi.cooker.wy3", "1" | "2" | "3", 3)
        | ("chunmi.cooker.wy4", "1" | "2", 3)
        | ("chunmi.cooker.zwz04", "1", 3) => ("cooker:0000A00B", "chunmi-spec", (3, "custom", "00007801", 1), &[
            ((3, "high-voltage", "00005003", 1), &[((16, "error-event-inf", "00000010", 1), "string")], "电压过高"),
            ((4, "low-voltage", "00005004", 1), &[((16, "error-event-inf", "00000010", 1), "string")], "电压过低"),
            ((5, "b-sensor-high", "00005005", 1), &[((16, "error-event-inf", "00000010", 1), "string")], "底部温度过高"),
            ((6, "t-sensor-high", "00005006", 1), &[((16, "error-event-inf", "00000010", 1), "string")], "顶部温度过高"),
            ((7, "igbt-sensor-high", "00005007", 1), &[((16, "error-event-inf", "00000010", 1), "string")], "功率模块温度过高"),
            ((11, "com-exception", "0000500b", 1), &[((16, "error-event-inf", "00000010", 1), "string")], "通信异常"),
        ]),
        ("chunmi.cooker.js5", "1" | "2", 3) => ("cooker:0000A00B", "chunmi-spec", (3, "custom", "00007801", 1), &[
            ((4, "low-voltage", "00005004", 1), &[], "电压过低"),
            ((5, "b-sensor-high", "00005005", 1), &[], "底部温度过高"),
            ((6, "t-sensor-high", "00005006", 1), &[], "顶部温度过高"),
        ]),
        ("chunmi.cooker.r1", "1", 4)
        | ("chunmi.cooker.r2", "1", 4)
        | ("chunmi.cooker.r401", "1", 4)
        | ("chunmi.cooker.tw1", "1", 4)
        | ("chunmi.cooker.ztw02", "1", 4)
        | ("chunmi.cooker.zwz01", "1", 4)
        | ("chunmi.cooker.zwz02", "1", 4) => ("cooker:0000A00B", "chunmi-spec", (4, "custom", "00007801", 1), &[
            ((1, "topsensorbad", "00005001", 1), &[], "顶部传感器故障"),
            ((2, "bottomsensorbad", "00005002", 1), &[], "底部传感器故障"),
            ((3, "wirebroken", "00005003", 1), &[], "线路故障"),
        ]),
        ("viomi.dishwasher.v17", "1", 6)
        | ("viomi.dishwasher.v23", "1" | "2", 6) => ("dishwasher:0000A034", "viomi-spec", (6, "function", "00007802", 1), &[
            ((1, "dry-finished", "00005001", 1), &[], "保鲜完成"),
        ]),
        ("viomi.dishwasher.v06", "1", 6)
        | ("viomi.dishwasher.v07", "1", 6)
        | ("viomi.dishwasher.v08", "1", 6)
        | ("viomi.dishwasher.v09", "1" | "2", 6)
        | ("viomi.dishwasher.v10", "1", 6)
        | ("viomi.dishwasher.v11", "1", 6)
        | ("viomi.dishwasher.v12", "1", 6)
        | ("viomi.dishwasher.v14", "1", 6)
        | ("viomi.dishwasher.v15", "1", 6) => ("dishwasher:0000A034", "viomi-spec", (6, "function", "00007803", 1), &[
            ((1, "dry-finished", "00005001", 1), &[], "保鲜完成"),
        ]),
        ("viomi.fridge.u56", "1", 8) => ("fridge:0000A00F", "viomi-spec", (8, "funtion", "00007803", 1), &[
            ((3, "refrigerat-door-open", "00005001", 1), &[], "冷藏室门已打开"),
            ((2, "fault", "00005002", 1), &[], "冰箱报告故障"),
        ]),
        ("viomi.fridge.u68", "1", 8)
        | ("viomi.fridge.u70", "1", 8)
        | ("viomi.fridge.u71", "1", 8) => ("fridge:0000A00F", "viomi-spec", (8, "funtion", "00007803", 1), &[
            ((3, "refrigerat-door-open", "00005003", 1), &[], "冷藏室门已打开"),
            ((2, "fault", "00005002", 1), &[], "冰箱报告故障"),
        ]),
        ("viomi.fridge.u69", "1", 8)
        | ("viomi.fridge.u73", "1", 8) => ("fridge:0000A00F", "viomi-spec", (8, "funtion", "00007803", 1), &[
            ((3, "refrigerat-door-open", "00005003", 1), &[], "冷藏室门已打开"),
            ((4, "freeze-door-open", "00005001", 1), &[], "冷冻室门已打开"),
            ((2, "fault", "00005002", 1), &[], "冰箱报告故障"),
        ]),
        ("viomi.fridge.u54", "1", 8)
        | ("viomi.fridge.u55", "1", 8)
        | ("viomi.fridge.u58", "1", 8)
        | ("viomi.fridge.u60", "1", 8)
        | ("viomi.fridge.u62", "1", 8)
        | ("viomi.fridge.u64", "1", 8) => ("fridge:0000A00F", "viomi-spec", (8, "funtion", "00007803", 1), &[
            ((3, "refrigerat-door-open", "00005003", 1), &[], "冷藏室门已打开"),
            ((4, "freeze-door-open", "00005004", 1), &[], "冷冻室门已打开"),
            ((2, "fault", "00005002", 1), &[], "冰箱报告故障"),
        ]),
        ("yunmi.fridge.u75", "1", 8) => ("fridge:0000A00F", "yunmi-spec", (8, "funtion", "00007803", 1), &[
            ((3, "refrigerat-door-open", "00005003", 1), &[], "冷藏室门已打开"),
            ((2, "fault", "00005002", 1), &[], "冰箱报告故障"),
        ]),
        ("viomi.fridge.x48", "1", 8)
        | ("viomi.fridge.x49", "1", 8)
        | ("viomi.fridge.x50", "1", 8) => ("fridge:0000A00F", "viomi-spec", (8, "information", "00007803", 1), &[
            ((5, "refrigerat-door-open", "00005005", 1), &[], "冷藏室门已打开"),
            ((6, "freeze-door-open", "00005006", 1), &[], "冷冻室门已打开"),
            ((4, "fault-happen", "00005004", 1), &[], "冰箱报告故障"),
        ]),
        ("viomi.fridge.u57", "1", 8) => ("fridge:0000A00F", "viomi-spec", (8, "information", "00007804", 1), &[
            ((3, "refrigerat-door-open", "00005001", 1), &[], "冷藏室门已打开"),
            ((4, "freeze-door-open", "00005003", 1), &[], "冷冻室门已打开"),
            ((2, "fault-happen", "00005002", 1), &[], "冰箱报告故障"),
        ]),
        ("xiaomi.hood.jws3", "1" | "2", 2)
        | ("xiaomi.hood.jws3p", "1" | "2", 2)
        | ("xiaomi.hood.max", "1" | "2", 2) => ("hood:0000A01B", "miot-spec-v2", (2, "hood", "0000782B", 1), &[
            ((5, "oil-cup-clean-remind", "000050A3", 1), &[], "油杯需要清洁"),
        ]),
        ("xiaomi.hood.cyp10", "1" | "2", 2)
        | ("xiaomi.hood.jws3h", "1", 2)
        | ("xiaomi.hood.jyjp2", "1" | "2" | "3" | "4", 2)
        | ("xiaomi.hood.jyjp3", "1" | "2" | "3", 2)
        | ("xiaomi.hood.jyjs20", "1" | "2", 2)
        | ("xiaomi.hood.jyjss2", "1" | "2" | "3", 2) => ("hood:0000A01B", "miot-spec-v2", (2, "hood", "0000782B", 1), &[
            ((7, "oil-cup-clean-remind", "000050A3", 1), &[], "油杯需要清洁"),
        ]),
        ("xiaomi.hood.jws3", "1" | "2", 7)
        | ("xiaomi.hood.jws3p", "1" | "2", 7) => ("hood:0000A01B", "miot-spec-v2", (7, "kitchen-stove", "00007869", 1), &[
            ((3, "cooking-finished", "0000501C", 1), &[], "灶具干烧风险"),
        ]),
        ("xiaomi.hood.cyp10", "2", 7)
        | ("xiaomi.hood.jyjs20", "2", 7) => ("hood:0000A01B", "miot-spec-v2", (7, "kitchen-stove", "00007869", 1), &[
            ((3, "cooking-finished", "0000501C", 2), &[], "灶具干烧风险"),
        ]),
        ("xiaomi.hood.jyjp3", "3", 7)
        | ("xiaomi.hood.jyjss2", "3", 7) => ("hood:0000A01B", "miot-spec-v2", (7, "kitchen-stove", "00007869", 1), &[
            ((3, "cooking-finished", "0000501C", 3), &[], "灶具干烧风险"),
        ]),
        ("xiaomi.hood.jyjp2", "4", 7) => ("hood:0000A01B", "miot-spec-v2", (7, "kitchen-stove", "00007869", 1), &[
            ((3, "cooking-finished", "0000501C", 4), &[], "灶具干烧风险"),
        ]),
        ("cykj.hood.jyj22", "5", 11) => ("hood:0000A01B", "miot-spec-v2", (11, "kitchen-stove", "00007869", 5), &[
            ((1, "cooking-finished", "0000501C", 5), &[], "灶具干烧风险"),
        ]),
        ("chunmi.juicer.jym1", "1", 3)
        | ("chunmi.juicer.jym2", "1", 3)
        | ("chunmi.juicer.jym3", "1", 3)
        | ("chunmi.juicer.jym4", "1", 3)
        | ("chunmi.juicer.mx1", "1" | "2", 3)
        | ("chunmi.juicer.twa1", "1", 3)
        | ("chunmi.juicer.uka1", "1", 3) => ("juicer:0000A04D", "chunmi-spec", (3, "customize", "00007801", 1), &[
            ((3, "bottomsensorbad", "00005003", 1), &[], "底部温控器故障"),
            ((4, "hvprotection", "00005004", 1), &[], "高压保护"),
            ((5, "lvprotection", "00005005", 1), &[], "低压保护"),
            ((6, "botsensorhigh", "00005006", 1), &[], "底部温度过高"),
            ((7, "communicatebad", "00005007", 1), &[], "通信故障"),
            ((9, "motor-error", "00005009", 1), &[], "电机过载"),
        ]),
        ("chunmi.oven.x13", "1", 3) => ("oven:0000A04E", "chunmi-spec", (3, "custom", "00007801", 1), &[
            ((5, "communicate-error", "00005005", 1), &[], "通信异常"),
        ]),
        ("chunmi.oven.x02", "1", 4) => ("oven:0000A04E", "chunmi-spec", (4, "custom", "00007801", 1), &[
            ((5, "communicate-error", "00005005", 1), &[], "通信异常"),
        ]),
        ("chunmi.oven.kqz1", "1" | "2", 4)
        | ("chunmi.oven.s1", "1" | "2" | "3", 4)
        | ("chunmi.oven.tsx8", "1" | "2", 4) => ("oven:0000A04E", "chunmi-spec", (4, "custom", "00007801", 1), &[
            ((6, "communicate-error", "00005006", 1), &[], "通信异常"),
            ((5, "hightemperature", "00005005", 1), &[], "烤箱高温报警"),
        ]),
        ("chunmi.oven.p1", "1" | "2", 4) => ("oven:0000A04E", "chunmi-spec", (4, "custom", "00007801", 1), &[
            ((6, "communicate-error", "00005006", 1), &[], "通信异常"),
        ]),
        ("xiaomi.oven.cmtsx8", "1", 4) => ("oven:0000A04E", "xiaomi-spec", (4, "custom", "00007801", 1), &[
            ((6, "communicate-error", "00005006", 1), &[], "通信异常"),
            ((5, "hightemperature", "00005005", 1), &[], "烤箱高温报警"),
        ]),
        ("gdyimu.vacuum.r1", "1", 5)
        | ("gdyimu.vacuum.r1da", "1", 5) => ("vacuum:0000A006", "gdyimu-spec", (5, "custom", "00007801", 1), &[
            ((17, "dust-no-fan", "00005011", 1), &[], "集尘座风机异常"),
        ]),
        ("zhimi.vacuum.l1", "1", 7)
        | ("zhimi.vacuum.w2max", "1", 7)
        | ("zhimi.vacuum.xa1", "1", 7)
        | ("zhimi.vacuum.xa2", "1", 7)
        | ("zhimi.vacuum.xa3", "1", 7) => ("vacuum:0000A006", "zhimi-spec", (7, "custom", "00007801", 1), &[
            ((17, "dust-no-fan", "0000500f", 1), &[], "集尘座风机异常"),
        ]),
        ("zhimi.vacuum.w2", "1", 7) => ("vacuum:0000A006", "zhimi-spec", (7, "custom", "00007804", 1), &[
            ((17, "dust-no-fan", "0000500f", 1), &[], "集尘座风机异常"),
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
        | ("roborock.vacuum.a52", "1", 8)
        | ("roborock.vacuum.a62", "1", 8)
        | ("roborock.vacuum.a66", "1", 8)
        | ("roborock.vacuum.a76", "1", 8) => ("vacuum:0000A006", "roborock-spec", (8, "roborock-vacuum", "00007802", 1), &[
            ((27, "clean-partial-done", "0000501b", 1), &[], "局部清扫完成"),
            ((35, "positioning-failed", "00005005", 1), &[], "定位失败"),
        ]),
        ("roborock.vacuum.a51", "1", 8)
        | ("roborock.vacuum.a64", "1", 8)
        | ("roborock.vacuum.a65", "1", 8)
        | ("roborock.vacuum.a69", "1", 8)
        | ("roborock.vacuum.a70", "1", 8)
        | ("roborock.vacuum.a72", "1", 8)
        | ("roborock.vacuum.a73", "1", 8)
        | ("roborock.vacuum.a74", "1", 8)
        | ("roborock.vacuum.a75", "1", 8) => ("vacuum:0000A006", "roborock-spec", (8, "roborock-vacuum", "00007802", 1), &[
            ((27, "clean-partial-done", "0000501b", 1), &[], "局部清扫完成"),
            ((35, "positioning-failed", "00005005", 1), &[], "定位失败"),
            ((37, "low-power-notify", "0000500d", 1), &[], "电量过低关机"),
        ]),
        ("dreame.vacuum.p2008", "1" | "2", 9)
        | ("dreame.vacuum.p2009", "1" | "2", 9)
        | ("dreame.vacuum.p2027", "1" | "2", 9)
        | ("dreame.vacuum.p2028", "1" | "2", 9)
        | ("dreame.vacuum.p2028a", "1", 9)
        | ("dreame.vacuum.p2029", "1" | "2" | "3", 9)
        | ("dreame.vacuum.p2036", "1", 9)
        | ("dreame.vacuum.p2041", "1", 9)
        | ("dreame.vacuum.p2041o", "1", 9)
        | ("dreame.vacuum.p2114o", "1", 9)
        | ("dreame.vacuum.p2140", "1", 9)
        | ("dreame.vacuum.p2140a", "1", 9)
        | ("dreame.vacuum.p2140o", "1", 9)
        | ("dreame.vacuum.p2140p", "1", 9)
        | ("dreame.vacuum.p2140q", "1", 9)
        | ("dreame.vacuum.p2148o", "1", 9)
        | ("dreame.vacuum.p2149o", "1", 9)
        | ("dreame.vacuum.p2150a", "1", 9)
        | ("dreame.vacuum.p2150b", "1", 9)
        | ("dreame.vacuum.p2150o", "1", 9)
        | ("dreame.vacuum.p2156o", "1", 9)
        | ("dreame.vacuum.p2157", "1", 9)
        | ("dreame.vacuum.p2187", "1", 9)
        | ("dreame.vacuum.p2259", "1", 9)
        | ("dreame.vacuum.r2104", "1" | "2", 9) => ("vacuum:0000A006", "miot-spec-v2", (9, "brush-cleaner", "0000784C", 1), &[
            ((1, "exception-occurred", "00005011", 1), &[], "主刷即将到期"),
            ((2, "exception-occurred", "00005011", 1), &[], "主刷已到期"),
        ]),
        ("dreame.vacuum.p2008", "1" | "2", 10)
        | ("dreame.vacuum.p2009", "1" | "2", 10)
        | ("dreame.vacuum.p2027", "1" | "2", 10)
        | ("dreame.vacuum.p2028", "1" | "2", 10)
        | ("dreame.vacuum.p2028a", "1", 10)
        | ("dreame.vacuum.p2029", "1" | "2" | "3", 10)
        | ("dreame.vacuum.p2036", "1", 10)
        | ("dreame.vacuum.p2041", "1", 10)
        | ("dreame.vacuum.p2041o", "1", 10)
        | ("dreame.vacuum.p2114o", "1", 10)
        | ("dreame.vacuum.p2140", "1", 10)
        | ("dreame.vacuum.p2140a", "1", 10)
        | ("dreame.vacuum.p2140o", "1", 10)
        | ("dreame.vacuum.p2140p", "1", 10)
        | ("dreame.vacuum.p2140q", "1", 10)
        | ("dreame.vacuum.p2148o", "1", 10)
        | ("dreame.vacuum.p2149o", "1", 10)
        | ("dreame.vacuum.p2150a", "1", 10)
        | ("dreame.vacuum.p2150b", "1", 10)
        | ("dreame.vacuum.p2150o", "1", 10)
        | ("dreame.vacuum.p2156o", "1", 10)
        | ("dreame.vacuum.p2157", "1", 10)
        | ("dreame.vacuum.p2187", "1", 10)
        | ("dreame.vacuum.p2259", "1", 10)
        | ("dreame.vacuum.r2104", "1" | "2", 10) => ("vacuum:0000A006", "miot-spec-v2", (10, "brush-cleaner", "0000784C", 1), &[
            ((1, "exception-occurred", "00005011", 1), &[], "边刷即将到期"),
            ((2, "exception-occurred", "00005011", 1), &[], "边刷已到期"),
        ]),
        ("dreame.vacuum.p2008", "1" | "2", 11)
        | ("dreame.vacuum.p2009", "1" | "2", 11)
        | ("dreame.vacuum.p2027", "1" | "2", 11)
        | ("dreame.vacuum.p2028", "1" | "2", 11)
        | ("dreame.vacuum.p2028a", "1", 11)
        | ("dreame.vacuum.p2029", "1" | "2" | "3", 11)
        | ("dreame.vacuum.p2036", "1", 11)
        | ("dreame.vacuum.p2041", "1", 11)
        | ("dreame.vacuum.p2041o", "1", 11)
        | ("dreame.vacuum.p2114o", "1", 11)
        | ("dreame.vacuum.p2140", "1", 11)
        | ("dreame.vacuum.p2140a", "1", 11)
        | ("dreame.vacuum.p2140o", "1", 11)
        | ("dreame.vacuum.p2140p", "1", 11)
        | ("dreame.vacuum.p2140q", "1", 11)
        | ("dreame.vacuum.p2148o", "1", 11)
        | ("dreame.vacuum.p2149o", "1", 11)
        | ("dreame.vacuum.p2150a", "1", 11)
        | ("dreame.vacuum.p2150b", "1", 11)
        | ("dreame.vacuum.p2150o", "1", 11)
        | ("dreame.vacuum.p2156o", "1", 11)
        | ("dreame.vacuum.p2157", "1", 11)
        | ("dreame.vacuum.p2187", "1", 11)
        | ("dreame.vacuum.p2259", "1", 11)
        | ("dreame.vacuum.r2104", "1" | "2", 11) => ("vacuum:0000A006", "miot-spec-v2", (11, "filter", "0000780B", 1), &[
            ((1, "exception-occurred", "00005011", 1), &[], "滤芯即将到期"),
            ((2, "exception-occurred", "00005011", 1), &[], "滤芯已到期"),
        ]),
        ("dreame.vacuum.r2215", "1" | "2", 16)
        | ("dreame.vacuum.r2216o", "1", 16)
        | ("dreame.vacuum.r2228o", "1", 16)
        | ("dreame.vacuum.r2228z", "1", 16)
        | ("dreame.vacuum.r2232a", "1", 16)
        | ("dreame.vacuum.r2232c", "1", 16)
        | ("dreame.vacuum.r2233", "1", 16)
        | ("dreame.vacuum.r2235", "1", 16)
        | ("dreame.vacuum.r2246", "1", 16)
        | ("dreame.vacuum.r2247", "1", 16)
        | ("dreame.vacuum.r2251o", "1", 16) => ("vacuum:0000A006", "dreame-spec", (16, "sensor", "0000780a", 1), &[
            ((1, "exception-occurred", "00005001", 1), &[], "传感器即将到期"),
            ((2, "exception-occurred", "00005002", 1), &[], "传感器已到期"),
        ]),
        ("dreame.vacuum.p2114a", "1", 18)
        | ("dreame.vacuum.p2114o", "1", 18)
        | ("dreame.vacuum.r2104", "1" | "2", 18)
        | ("dreame.vacuum.r2210", "1", 18)
        | ("dreame.vacuum.r2211o", "1", 18)
        | ("dreame.vacuum.r2228", "1", 18)
        | ("dreame.vacuum.r2254", "1" | "2" | "3", 18) => ("vacuum:0000A006", "dreame-spec", (18, "mop", "0000780c", 1), &[
            ((1, "exception-occurred", "00005001", 1), &[], "拖布即将到期"),
            ((2, "exception-occurred", "00005002", 1), &[], "拖布已到期"),
        ]),
        ("dreame.vacuum.p2027", "2", 18) => ("vacuum:0000A006", "dreame-spec", (18, "mop", "0000780c", 2), &[
            ((1, "exception-occurred", "00005001", 2), &[], "拖布即将到期"),
            ((2, "exception-occurred", "00005002", 2), &[], "拖布已到期"),
        ]),
        ("madv.cateye.dlc5jz", "1", 10)
        | ("madv.cateye.dlowle", "1", 10)
        | ("madv.cateye.mi2gt", "1", 10)
        | ("madv.cateye.mic2jz", "1", 10)
        | ("madv.cateye.miv2jz", "1", 10)
        | ("madv.cateye.owlg2", "1", 10) => ("video-doorbell:0000A03A", "madv-spec", (10, "madv-doorbell", "00007801", 1), &[
            ((19, "doorbell-rings", "00005010", 1), &[((35, "fileid", "00000023", 1), "string")], "有人按响门铃"),
        ]),
        ("viomi.washer.sd13", "1", 4) => ("washer:0000A01F", "viomi-spec", (4, "consumables", "00007801", 1), &[
            ((1, "wash-end", "00005001", 1), &[((1, "detergent-consume", "00000001", 1), "uint16"), ((2, "softener-consume", "00000002", 1), "uint16"), ((3, "disinfectant-consume", "00000003", 1), "uint16"), ((4, "mode", "00000004", 1), "uint8"), ((5, "power-consumption", "00000005", 1), "uint16"), ((6, "water-consumption", "00000006", 1), "uint16"), ((7, "working-time", "00000007", 1), "uint16")], "洗涤完成"),
        ]),
        ("viomi.washer.v17", "1", 4)
        | ("viomi.washer.v18", "1", 4)
        | ("viomi.washer.v22", "1", 4)
        | ("viomi.washer.v26", "1", 4)
        | ("viomi.washer.v27", "1", 4)
        | ("viomi.washer.v28", "1", 4)
        | ("viomi.washer.v32", "1", 4)
        | ("viomi.washer.v36", "1", 4)
        | ("viomi.washer.v40", "1", 4)
        | ("viomi.washer.v41", "1", 4) => ("washer:0000A01F", "viomi-spec", (4, "consumables", "00007801", 1), &[
            ((1, "wash-end", "00005001", 1), &[((3, "detergent-consume", "00000003", 1), "uint16"), ((6, "softener-consume", "00000006", 1), "uint16"), ((9, "disinfectant-consume", "00000009", 1), "uint16"), ((11, "mode", "0000000b", 1), "uint8"), ((12, "power-consumption", "0000000c", 1), "uint16"), ((13, "water-consumption", "0000000d", 1), "uint16"), ((14, "working-time", "0000000e", 1), "uint16")], "洗涤完成"),
        ]),
        ("mibx2.washer.v1", "1" | "2", 5)
        | ("mibx2.washer.v11", "1", 5)
        | ("mibx2.washer.v11rm", "1", 5)
        | ("mibx2.washer.v15", "1", 5)
        | ("mibx2.washer.v15rm", "1", 5)
        | ("mibx2.washer.v2", "1", 5) => ("washer:0000A01F", "mibx2-spec", (5, "push", "00007802", 1), &[
            ((1, "de", "00005001", 1), &[], "洗衣机门锁异常"),
            ((2, "ie", "00005002", 1), &[], "进水异常"),
            ((3, "oe", "00005003", 1), &[], "排水异常"),
            ((4, "pe", "00005004", 1), &[], "水位异常"),
            ((5, "fe", "00005005", 1), &[], "水位溢出"),
            ((6, "te", "00005006", 1), &[], "水温异常"),
            ((7, "teo", "00005007", 1), &[], "温度传感器故障"),
            ((8, "te-one", "00005008", 1), &[], "烘干进风口温度故障"),
            ((9, "te-two", "00005009", 1), &[], "烘干出风口温度故障"),
            ((10, "dhe", "0000500a", 1), &[], "烘干加热器故障"),
            ((11, "dfe", "0000500b", 1), &[], "烘干风机故障"),
            ((12, "ue", "0000500c", 1), &[], "脱水不平衡"),
            ((13, "ee", "0000500d", 1), &[], "存储器故障"),
            ((14, "pf", "0000500e", 1), &[], "断电异常"),
            ((15, "c-ten", "0000500f", 1), &[], "电机驱动板不匹配"),
            ((16, "c-six-four", "00005010", 1), &[], "电机通信异常"),
            ((17, "le", "00005011", 1), &[], "电机堵转"),
            ((18, "ce", "00005012", 1), &[], "电机缺相"),
            ((19, "e-five-two", "00005013", 1), &[], "电机过流"),
            ((20, "e-five-seven", "00005014", 1), &[], "电机驱动过热"),
            ((21, "e-five-three", "00005015", 1), &[], "测温电路故障"),
            ((22, "dce", "00005016", 1), &[], "电机供电异常"),
        ]),
        ("chunmi.waterpuri.600j6", "1" | "2" | "3", 7)
        | ("chunmi.waterpuri.800f3p", "1" | "2" | "3", 7)
        | ("chunmi.waterpuri.qc1200", "1", 7)
        | ("chunmi.waterpuri.qc1600", "1", 7)
        | ("chunmi.waterpuri.tk1200", "1", 7)
        | ("chunmi.waterpuri.tkj10", "1", 7) => ("water-purifier:0000A013", "chunmi-spec", (7, "custom", "00007801", 1), &[
            ((14, "leak-guard-alarm", "0000500e", 1), &[], "漏水报警"),
        ]),
        ("chunmi.waterpuri.600f2", "2" | "3" | "4", 7)
        | ("chunmi.waterpuri.800f3", "2" | "3" | "4", 7) => ("water-purifier:0000A013", "chunmi-spec", (7, "custom", "00007801", 1), &[
            ((14, "leak-guard-alarm", "0000500e", 2), &[], "漏水报警"),
        ]),
        ("chunmi.ihcooker.cb", "1", 3)
        | ("chunmi.ihcooker.cbhw", "1", 3)
        | ("chunmi.ihcooker.slim", "1", 3)
        | ("chunmi.ihcooker.tkcbeu", "1" | "2", 3)
        | ("chunmi.ihcooker.tkcbjp", "1", 3)
        | ("chunmi.ihcooker.v1joy", "1", 3)
        | ("chunmi.ihcooker.v1tk", "1", 3)
        | ("chunmi.ihcooker.v2", "1" | "2" | "3", 3)
        | ("chunmi.ihcooker.zwz03", "1", 3) => ("induction-cooker:0000A033", "chunmi-spec", (3, "custom", "00007801", 1), &[
            ((3, "hvprotection", "00005003", 1), &[], "高压保护"),
            ((4, "lvprotection", "00005004", 1), &[], "低压保护"),
            ((5, "botsensorhigh", "00005005", 1), &[], "底部温度过高"),
            ((6, "igbtsensorhigh", "00005006", 1), &[], "功率模块温度过高"),
            ((7, "igbtsensorbad", "00005007", 1), &[], "功率模块温度传感器故障"),
            ((8, "bottomsensorbad", "00005008", 1), &[], "底部温度传感器故障"),
            ((9, "communicatebad", "00005009", 1), &[], "通信故障"),
            ((10, "wirebroken", "0000500a", 1), &[], "加热板故障"),
        ]),
        ("midjd6.fridge.536", "1" | "2", 5)
        | ("midjd6.fridge.536b", "1", 5)
        | ("midjd6.fridge.540", "1", 5)
        | ("midjd6.fridge.540b", "1", 5)
        | ("midjd6.fridge.610", "1", 5)
        | ("midjd6.fridge.6103", "1", 5)
        | ("midjd6.fridge.6103b", "1", 5)
        | ("midjd6.fridge.610b", "1", 5)
        | ("midjd6.fridge.v1", "1", 5) => ("fridge:0000A00F", "midjd6-spec", (5, "fault", "00007801", 1), &[
            ((1, "fault-happen", "00005001", 1), &[], "冰箱报告故障"),
        ]),
        ("viomi.fridge.b3", "1", 8)
        | ("viomi.fridge.b4", "1", 8)
        | ("viomi.fridge.b5", "1", 8)
        | ("viomi.fridge.b6", "1", 8)
        | ("viomi.fridge.b7", "1", 8)
        | ("viomi.fridge.b9", "1", 8)
        | ("viomi.fridge.u28", "1", 8)
        | ("viomi.fridge.u32", "1", 8)
        | ("viomi.fridge.u34", "1", 8)
        | ("viomi.fridge.u35", "1", 8)
        | ("viomi.fridge.u36", "1", 8)
        | ("viomi.fridge.u37", "1", 8)
        | ("viomi.fridge.u38", "1", 8)
        | ("viomi.fridge.u39", "1", 8)
        | ("viomi.fridge.u40", "1", 8)
        | ("viomi.fridge.u41", "1", 8)
        | ("viomi.fridge.u42", "1", 8)
        | ("viomi.fridge.u43", "1", 8)
        | ("viomi.fridge.u44", "1", 8)
        | ("viomi.fridge.u45", "1", 8)
        | ("viomi.fridge.u46", "1", 8)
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
            ((4, "fault-happen", "00005004", 1), &[], "冰箱报告故障"),
        ]),
        ("viomi.fridge.u26", "1", 8)
        | ("viomi.fridge.u29", "1", 8)
        | ("viomi.fridge.u30", "1", 8)
        | ("viomi.fridge.u31", "1", 8) => ("fridge:0000A00F", "viomi-spec", (8, "info", "00007804", 1), &[
            ((4, "fault-happen", "00005001", 1), &[], "冰箱报告故障"),
        ]),
        ("viomi.fridge.x21", "1", 8) => ("fridge:0000A00F", "viomi-spec", (8, "info", "00007804", 1), &[
            ((4, "fault-happen", "00005003", 1), &[], "冰箱报告故障"),
        ]),
        ("viomi.hood.v12", "1" | "2" | "3", 6)
        | ("viomi.hood.v2", "1", 6)
        | ("viomi.hood.v5", "1", 6)
        | ("viomi.hood.v6", "1", 6)
        | ("viomi.hood.v7", "1", 6) => ("hood:0000A01B", "viomi-spec", (6, "stove", "00007801", 1), &[
            ((1, "work-remine", "00005001", 1), &[], "灶具连续工作提醒"),
        ]),
        ("viomi.hood.v8", "1" | "2", 5) => ("hood:0000A01B", "viomi-spec", (5, "stove", "00007801", 1), &[
            ((1, "work-remine", "00005001", 1), &[], "灶具连续工作提醒"),
        ]),
        ("viomi.vacuum.v11", "1", 7) => ("vacuum:0000A006", "viomi-spec", (7, "viomi-vacuum", "00007804", 1), &[
            ((1, "clean-end", "00005001", 1), &[((1, "clean-start-time", "00000001", 1), "int64"), ((2, "clean-use-time", "00000002", 1), "uint32"), ((3, "clean-area", "00000003", 1), "uint32"), ((4, "clean-map-url", "00000004", 1), "string"), ((5, "clean-mode", "00000005", 1), "uint8"), ((6, "clean-way", "00000006", 1), "uint8")], "清扫完成"),
        ]),
        ("viomi.vacuum.v12", "1", 4)
        | ("viomi.vacuum.v13", "1" | "2", 4)
        | ("viomi.vacuum.v17", "1", 4)
        | ("viomi.vacuum.v18", "1", 4)
        | ("viomi.vacuum.v19", "1" | "2", 4)
        | ("viomi.vacuum.v20", "1", 4)
        | ("viomi.vacuum.v21", "1", 4)
        | ("viomi.vacuum.v25", "1", 4)
        | ("viomi.vacuum.v29", "1", 4)
        | ("viomi.vacuum.v35", "1", 4) => ("vacuum:0000A006", "viomi-spec", (4, "viomi-vacuum", "00007801", 1), &[
            ((4, "clean-end", "00005004", 1), &[((25, "clean-start-time", "00000017", 1), "int64"), ((26, "clean-use-time", "00000018", 1), "uint32"), ((27, "clean-area", "00000019", 1), "uint32"), ((28, "clean-map-url", "0000001a", 1), "string"), ((29, "clean-mode", "0000001b", 1), "uint8"), ((30, "clean-way", "0000001c", 1), "uint8")], "清扫完成"),
        ]),
        ("viomi.vacuum.v15", "1", 4)
        | ("viomi.vacuum.v22", "1", 4)
        | ("viomi.vacuum.v23", "1" | "2", 4)
        | ("viomi.vacuum.v24", "1", 4)
        | ("viomi.vacuum.v27", "1", 4)
        | ("viomi.vacuum.v36", "1" | "2", 4)
        | ("viomi.vacuum.v37", "1", 4)
        | ("viomi.vacuum.v38", "1" | "2", 4)
        | ("viomi.vacuum.v40", "1" | "2", 4)
        | ("viomi.vacuum.v41", "1", 4) => ("vacuum:0000A006", "viomi-spec", (4, "viomi-vacuum", "00007801", 1), &[
            ((4, "clean-end", "00005004", 1), &[((25, "clean-start-time", "00000017", 1), "int64"), ((26, "clean-use-time", "00000018", 1), "uint32"), ((27, "clean-area", "00000019", 1), "uint32"), ((28, "clean-map-url", "0000001a", 1), "string"), ((29, "clean-mode", "0000001b", 1), "uint8"), ((30, "clean-way", "0000001c", 1), "uint8")], "清扫完成"),
            ((5, "upload-clean-record", "00005005", 1), &[], "清扫完成"),
        ]),
        ("viomi.vacuum.v53", "1", 4)
        | ("viomi.vacuum.v56", "1", 4) => ("vacuum:0000A006", "viomi-spec", (4, "viomi-vacuum", "00007801", 1), &[
            ((5, "upload-clean-record", "00005005", 1), &[], "清扫完成"),
        ]),
        ("viomi.waterheater.m1", "1" | "2", 3) => ("water-heater:0000A02A", "viomi-spec", (3, "function", "00007801", 1), &[
            ((1, "wash-overtime", "00005001", 1), &[], "洗浴超时"),
        ]),
        ("viomi.waterheater.u17", "1", 4)
        | ("viomi.waterheater.u18", "1", 4)
        | ("viomi.waterheater.u19", "1", 4)
        | ("viomi.waterheater.u22", "1", 4)
        | ("viomi.waterheater.u23", "1", 4)
        | ("viomi.waterheater.u24", "1", 4)
        | ("viomi.waterheater.u25", "1", 4)
        | ("viomi.waterheater.u26", "1", 4)
        | ("viomi.waterheater.u27", "1", 4)
        | ("viomi.waterheater.u29", "1", 4)
        | ("viomi.waterheater.u30", "1", 4)
        | ("viomi.waterheater.u31", "1", 4)
        | ("viomi.waterheater.u32", "1", 4)
        | ("viomi.waterheater.u33", "1", 4)
        | ("viomi.waterheater.u34", "1", 4)
        | ("viomi.waterheater.u36", "1", 4)
        | ("viomi.waterheater.u37", "1", 4)
        | ("viomi.waterheater.u38", "1", 4)
        | ("viomi.waterheater.u39", "1", 4)
        | ("viomi.waterheater.u40", "1", 4)
        | ("viomi.waterheater.u41", "1", 4)
        | ("viomi.waterheater.u42", "1", 4)
        | ("viomi.waterheater.u43", "1", 4)
        | ("viomi.waterheater.u48", "1", 4)
        | ("viomi.waterheater.u49", "1", 4)
        | ("viomi.waterheater.u50", "1", 4)
        | ("viomi.waterheater.u51", "1", 4)
        | ("viomi.waterheater.u52", "1", 4)
        | ("viomi.waterheater.u53", "1", 4)
        | ("viomi.waterheater.u55", "1", 4) => ("water-heater:0000A02A", "viomi-spec", (4, "function", "00007802", 1), &[
            ((1, "wash-overtime", "00005001", 1), &[], "洗浴超时"),
        ]),
        ("viomi.waterheater.u57", "1", 4)
        | ("viomi.waterheater.u62", "1", 4)
        | ("viomi.waterheater.u63", "1", 4)
        | ("viomi.waterheater.u65", "1", 4)
        | ("viomi.waterheater.u66", "1", 4) => ("water-heater:0000A02A", "viomi-spec", (4, "function", "00007801", 1), &[
            ((1, "wash-overtime", "00005001", 1), &[], "洗浴超时"),
        ]),
        ("viomi.waterheater.u67", "1", 3)
        | ("viomi.waterheater.u68", "1", 3)
        | ("viomi.waterheater.u69", "1", 3)
        | ("viomi.waterheater.u70", "1", 3)
        | ("viomi.waterheater.u72", "1", 3)
        | ("viomi.waterheater.u73", "1", 3) => ("water-heater:0000A02A", "viomi-spec", (3, "water-heater-ext", "00007801", 1), &[
            ((1, "wash-overtime", "00005001", 1), &[], "洗浴超时"),
        ]),
        ("xiaomi.ihcooker.cmg28", "1" | "2" | "3", 3) => ("induction-cooker:0000A033", "xiaomi-spec", (3, "custom", "00007801", 1), &[
            ((3, "hvprotection", "00005003", 1), &[], "高压保护"),
            ((4, "lvprotection", "00005004", 1), &[], "低压保护"),
            ((5, "botsensorhigh", "00005005", 1), &[], "底部温度过高"),
            ((6, "igbtsensorhigh", "00005006", 1), &[], "功率模块温度过高"),
            ((7, "igbtsensorbad", "00005007", 1), &[], "功率模块温度传感器故障"),
            ((8, "bottomsensorbad", "00005008", 1), &[], "底部温度传感器故障"),
            ((9, "communicatebad", "00005009", 1), &[], "通信故障"),
            ((10, "wirebroken", "0000500a", 1), &[], "加热板故障"),
        ]),
        ("yunmi.waterheater.u74", "1", 3)
        | ("yunmi.waterheater.u75", "1" | "2", 3)
        | ("yunmi.waterheater.u77", "1:0000D06A", 3)
        | ("yunmi.waterheater.u78", "1:0000D06A", 3)
        | ("yunmi.waterheater.u79", "1:0000D06A", 3)
        | ("yunmi.waterheater.u81", "1:0000D06A", 3)
        | ("yunmi.waterheater.u82", "1:0000D06A", 3)
        | ("yunmi.waterheater.u83", "1:0000D06A", 3)
        | ("yunmi.waterheater.u84", "1:0000D06A", 3) => ("water-heater:0000A02A", "yunmi-spec", (3, "water-heater-ext", "00007801", 1), &[
            ((1, "wash-overtime", "00005001", 1), &[], "洗浴超时"),
        ]),
        ("yunmi.waterheater.u80", "1:0000D06A", 3) => ("water-heater:0000A02A", "yunmi-spec", (3, "water-heater-ext", "00007802", 1), &[
            ((1, "wash-overtime", "00005001", 1), &[], "洗浴超时"),
        ]),
        ("zimi.waterheater.h01", "1" | "2", 3) => ("water-heater:0000A02A", "zimi-spec", (3, "function", "00007801", 1), &[
            ((1, "wash-overtime", "00005001", 1), &[], "洗浴超时"),
        ]),
        _ => return None,
    })
}

use super::{
    list,
    vendor::{signal, unique},
    Kind, Signal,
};
use serde_json::{json, Value};

// Private properties require the exact device, revision, IDs and wire format.
// In particular a writable reset setting must never become a life reading.
#[rustfmt::skip]
pub(super) fn properties(model:&str,typ:&str,si:u32,s:&Value,out:&mut Vec<Signal>){
    let Some((brand,rest))=model.split_once('.') else{return;};
    let Some((_,sku))=rest.split_once('.') else{return;};
    let tag=format!("{brand}-{sku}");
    let Some((family,version))=typ.strip_prefix("urn:miot-spec-v2:device:").and_then(|v|v.split_once(&format!(":{tag}:"))) else{return;};
    for p in list(s,"properties"){
        let Some(i)=super::iid(p) else {continue;};
        let (device,service,property,fmt,label)= match (model,version,si,i){
            ("xiaomi.aircondition.mt0", "1" | "2", 15, 1) => ("air-conditioner:0000A004",format!("urn:xiaomi-spec:service:air-fresh-more:00007807:{tag}:1"),format!("urn:xiaomi-spec:property:filter-life:00000001:{tag}:1"),"uint8","滤芯余量"),
            ("xiaomi.aircondition.c17", "1" | "2", 15, 1)
            | ("xiaomi.aircondition.c19", "1" | "2", 15, 1)
            | ("xiaomi.aircondition.mt6", "1" | "2" | "3" | "4" | "5" | "6", 15, 1) => ("air-conditioner:0000A004",format!("urn:xiaomi-spec:service:filter-life:00007807:{tag}:1"),format!("urn:xiaomi-spec:property:filter-life:00000001:{tag}:1"),"uint8","滤芯余量"),
            ("nwt.airp.kj02", "1:0000D050", 6, 2)
            | ("nwt.airp.lusair", "1:0000D050", 6, 2) => ("air-purifier:0000A007",format!("urn:nwt-spec:service:syn:00007801:{tag}:1"),format!("urn:nwt-spec:property:filter-life:00000002:{tag}:1"),"uint8","滤芯余量"),
            ("zhimi.airp.ja2", "1", 9, 8) => ("air-purifier:0000A007",format!("urn:zhimi-spec:service:custom-service:00007801:{tag}:1"),format!("urn:zhimi-spec:property:hchofilter-lifelevel:00000008:{tag}:1"),"uint8","除醛滤芯余量"),
            ("rinnai.boiler.c35", "1", 3, 50) => ("boiler:0000A0E8",format!("urn:miot-spec-v2:service:water-heater:0000783E:{tag}:1"),format!("urn:miot-spec-v2:property:water-shortage-status:00000366:{tag}:1"),"bool","缺水"),
            ("ishima.derh.001", "1", 4, 3)
            | ("ishima.derh.002", "1", 4, 3) => ("dehumidifier:0000A02D",format!("urn:ishima-spec:service:custom:00007801:{tag}:1"),format!("urn:ishima-spec:property:tank-full:00000003:{tag}:1"),"bool","水箱已满或取出"),
            ("ishima.derh.012a", "1", 6, 1) => ("dehumidifier:0000A02D",format!("urn:ishima-spec:service:custom:00007801:{tag}:1"),format!("urn:ishima-spec:property:tank-full:00000001:{tag}:1"),"bool","水箱已满或取出"),
            ("deerma.humidifier.300dw", "1", 5, 2)
            | ("deerma.humidifier.990dw", "1", 5, 2) => ("humidifier:0000A00E",format!("urn:deerma-spec:service:custom:00007801:{tag}:1"),format!("urn:deerma-spec:property:water-shortage-fault:00000002:{tag}:1"),"bool","缺水"),
            ("deerma.humidifier.jsq3", "1", 7, 1)
            | ("deerma.humidifier.jsq4", "1", 7, 1)
            | ("deerma.humidifier.jsq5", "1", 7, 1)
            | ("deerma.humidifier.jsq6", "1", 7, 1)
            | ("deerma.humidifier.jsqm", "1", 7, 1)
            | ("deerma.humidifier.jsqs", "1" | "2" | "3", 7, 1) => ("humidifier:0000A00E",format!("urn:deerma-spec:service:custom:00007801:{tag}:1"),format!("urn:deerma-spec:property:water-shortage-fault:00000001:{tag}:1"),"bool","缺水"),
            ("deerma.humidifier.jsq2g", "1", 7, 2)
            | ("deerma.humidifier.jsq2w", "1", 7, 2) => ("humidifier:0000A00E",format!("urn:deerma-spec:service:custom:00007801:{tag}:1"),format!("urn:deerma-spec:property:water-shortage-fault:00000002:{tag}:1"),"bool","缺水"),
            ("xiaomi.humidifier.jsq2g", "1:0000D061", 7, 2)
            | ("xiaomi.humidifier.jsq2w", "1:0000D061", 7, 2) => ("humidifier:0000A00E",format!("urn:xiaomi-spec:service:custom:00007801:{tag}:1"),format!("urn:xiaomi-spec:property:water-shortage-fault:00000002:{tag}:1"),"bool","缺水"),
            ("cuco.plug.cp2d", "1", 6, 3) => ("outlet:0000A002",format!("urn:cuco-spec:service:other-setting:00007801:{tag}:1"),format!("urn:cuco-spec:property:overload-alarm:00000003:{tag}:1"),"bool","过载报警"),
            ("cuco.plug.cp2ac", "1:0000D030", 6, 3) => ("outlet:0000A002",format!("urn:cuco-spec:service:other-setting:00007803:{tag}:1"),format!("urn:cuco-spec:property:overload-alarm:00000003:{tag}:1"),"bool","过载报警"),
            ("cuco.plug.cp1md", "1", 8, 3) => ("outlet:0000A002",format!("urn:cuco-spec:service:cyc:00007804:{tag}:1"),format!("urn:cuco-spec:property:overload-alarm:00000003:{tag}:1"),"bool","过载报警"),
            ("jxdh.pet_waterer.cw001", "1", 2, 10)
            | ("xiaomi.pet_waterer.70m2", "1" | "2", 2, 10)
            | ("xiaomi.pet_waterer.iv02", "1" | "2", 2, 10)
            | ("xiaomi.pet_waterer.uvc", "1", 2, 10) => ("pet-drinking-fountain:0000A067",format!("urn:miot-spec-v2:service:pet-drinking-fountain:00007850:{tag}:1"),format!("urn:miot-spec-v2:property:water-shortage-status:00000366:{tag}:1"),"bool","缺水"),
            ("xiaomi.pet_waterer.002", "1", 2, 1067) => ("pet-drinking-fountain:0000A067",format!("urn:miot-spec-v2:service:pet-drinking-fountain:00007850:{tag}:1"),format!("urn:miot-spec-v2:property:water-shortage-status:00000366:{tag}:1"),"bool","缺水"),
            ("xiaomi.pet_waterer.70m2", "1" | "2", 9, 5)
            | ("xiaomi.pet_waterer.uvc", "1", 9, 5) => ("pet-drinking-fountain:0000A067",format!("urn:xiaomi-spec:service:pet-waterer-costom:00007801:{tag}:1"),format!("urn:xiaomi-spec:property:low-battery:00000001:{tag}:1"),"bool","设备报告低电量"),
            ("xiaomi.pet_waterer.iv02", "1" | "2", 9, 5) => ("pet-drinking-fountain:0000A067",format!("urn:xiaomi-spec:service:pet-waterer-costom:00007801:{tag}:1"),format!("urn:xiaomi-spec:property:low-battery:00000005:{tag}:1"),"bool","设备报告低电量"),
            ("xiaomi.switch.scr2", "1:0000D045", 16, 1)
            | ("xiaomi.switch.scr2h", "1:0000D045", 16, 1) => ("switch:0000A003",format!("urn:xiaomi-spec:service:switch-fault:00007803:{tag}:1"),format!("urn:xiaomi-spec:property:battery-low:00000001:{tag}:1"),"bool","设备报告低电量"),
            ("xiaomi.cleaner.4max", "1" | "2", 12, 1)
            | ("xiaomi.cleaner.4pro", "1" | "2" | "3", 12, 1)
            | ("xiaomi.cleaner.g40m", "1" | "2", 12, 1) => ("vacuum-cleaner:0000A06B",format!("urn:miot-spec-v2:service:cotton-filter:0000794D:{tag}:1"),format!("urn:miot-spec-v2:property:cotton-filter-life-level:000005FE:{tag}:1"),"uint8","过滤棉余量"),
            ("narwa.vacuum.001", "1", 6, 1)
            | ("narwa.vacuum.ax11", "1", 6, 1)
            | ("narwa.vacuum.ax12", "1", 6, 1)
            | ("narwa.vacuum.ax17", "1", 6, 1)
            | ("narwa.vacuum.ax18", "1", 6, 1)
            | ("narwa.vacuum.ax19", "1", 6, 1)
            | ("narwa.vacuum.ax7mi", "1", 6, 1)
            | ("narwa.vacuum.cx2", "1", 6, 1)
            | ("narwa.vacuum.cx3mi", "1", 6, 1)
            | ("narwa.vacuum.cx3p", "1", 6, 1)
            | ("narwa.vacuum.cx4", "1", 6, 1)
            | ("narwa.vacuum.cx7", "1", 6, 1)
            | ("narwa.vacuum.j4lmi", "1", 6, 1)
            | ("narwa.vacuum.j4mi", "1", 6, 1)
            | ("narwa.vacuum.j4pmi", "1", 6, 1)
            | ("narwa.vacuum.j5", "1", 6, 1)
            | ("narwa.vacuum.j5x", "1", 6, 1) => ("vacuum:0000A006",format!("urn:miot-spec-v2:service:sterilizer-module:000078C4:{tag}:1"),format!("urn:miot-spec-v2:property:sterilizer-module-life-level:00000179:{tag}:1"),"uint8","除菌模块余量"),
            ("narwa.vacuum.001", "1", 7, 1)
            | ("narwa.vacuum.ax11", "1", 7, 1)
            | ("narwa.vacuum.ax12", "1", 7, 1)
            | ("narwa.vacuum.ax17", "1", 7, 1)
            | ("narwa.vacuum.ax18", "1", 7, 1)
            | ("narwa.vacuum.ax19", "1", 7, 1)
            | ("narwa.vacuum.ax24", "1", 7, 1)
            | ("narwa.vacuum.ax25", "1", 7, 1)
            | ("narwa.vacuum.ax7mi", "1", 7, 1)
            | ("narwa.vacuum.cx2", "1", 7, 1)
            | ("narwa.vacuum.cx3mi", "1", 7, 1)
            | ("narwa.vacuum.cx3p", "1", 7, 1)
            | ("narwa.vacuum.cx4", "1", 7, 1)
            | ("narwa.vacuum.cx7", "1", 7, 1)
            | ("narwa.vacuum.j4lmi", "1", 7, 1)
            | ("narwa.vacuum.j4mi", "1", 7, 1)
            | ("narwa.vacuum.j4pmi", "1", 7, 1)
            | ("narwa.vacuum.j5", "1", 7, 1)
            | ("narwa.vacuum.j5c", "1", 7, 1)
            | ("narwa.vacuum.j5x", "1", 7, 1) => ("vacuum:0000A006",format!("urn:miot-spec-v2:service:sensor-clean-alert:000078C3:{tag}:1"),format!("urn:miot-spec-v2:property:sensor-clean-alert-life-level:00000177:{tag}:1"),"uint8","传感器清洁周期余量"),
            ("eco.vacuum.t10oaw", "1", 7, 1)
            | ("eco.vacuum.x1oaww", "1", 7, 1)
            | ("eco.vacuum.x1omaw", "1", 7, 1)
            | ("eco.vacuum.x1prom", "1", 7, 1)
            | ("miot.vacuum.22222", "1", 7, 1)
            | ("miot.vacuum.dl1", "1", 7, 1)
            | ("miot.vacuum.fdl1", "1", 7, 1)
            | ("tuya.vacuum.pt016", "1", 7, 1)
            | ("yeedi.vacuum.k780p", "1", 7, 1)
            | ("yeedi.vacuum.k800", "1", 7, 1) => ("vacuum:0000A006",format!("urn:miot-spec-v2:service:sterilizer-module:000078C4:{tag}:1"),format!("urn:miot-spec-v2:property:sterilizer-module-life-level:00000179:{tag}:1"),"uint8","除菌模块余量"),
            ("miot.vacuum.22222", "1", 8, 1)
            | ("miot.vacuum.dl1", "1", 8, 1)
            | ("miot.vacuum.fdl1", "1", 8, 1)
            | ("tuya.vacuum.pt016", "1", 8, 1)
            | ("yeedi.vacuum.k780p", "1", 8, 1)
            | ("yeedi.vacuum.k800", "1", 8, 1) => ("vacuum:0000A006",format!("urn:miot-spec-v2:service:sensor-clean-alert:000078C3:{tag}:1"),format!("urn:miot-spec-v2:property:sensor-clean-alert-life-level:00000177:{tag}:1"),"uint8","传感器清洁周期余量"),
            ("zhimi.vacuum.r5", "1", 8, 1)
            | ("zhimi.vacuum.r5l", "1", 8, 1) => ("vacuum:0000A006",format!("urn:zhimi-spec:service:filter:00007802:{tag}:1"),format!("urn:zhimi-spec:property:filter-life-level:00000001:{tag}:1"),"uint8","滤网余量"),
            ("zhimi.vacuum.r5", "1", 9, 2)
            | ("zhimi.vacuum.r5l", "1", 9, 2) => ("vacuum:0000A006",format!("urn:zhimi-spec:service:brush-cleaner:00007803:{tag}:1"),format!("urn:zhimi-spec:property:brush-life-level:00000002:{tag}:1"),"uint8","主刷余量"),
            ("zhimi.vacuum.r5", "1", 10, 2)
            | ("zhimi.vacuum.r5l", "1", 10, 2) => ("vacuum:0000A006",format!("urn:zhimi-spec:service:brush-cleaner:00007804:{tag}:1"),format!("urn:zhimi-spec:property:brush-life-level:00000002:{tag}:1"),"uint8","边刷余量"),
            ("gdyimu.vacuum.g1m", "1", 11, 1) => ("vacuum:0000A006",format!("urn:gdyimu-spec:service:filter:00007805:{tag}:1"),format!("urn:gdyimu-spec:property:filter-life-level:00000001:{tag}:1"),"uint8","滤芯余量"),
            ("zhimi.vacuum.ga1", "1", 11, 1)
            | ("zhimi.vacuum.hd1", "1" | "2", 11, 1) => ("vacuum:0000A006",format!("urn:zhimi-spec:service:filter:00007805:{tag}:1"),format!("urn:zhimi-spec:property:filter-life-level:00000001:{tag}:1"),"uint8","滤芯余量"),
            ("zhimi.vacuum.w2", "1", 13, 2) => ("vacuum:0000A006",format!("urn:zhimi-spec:service:brush-cleaner:00007801:{tag}:1"),format!("urn:zhimi-spec:property:brush-life-level:00000002:{tag}:1"),"uint8","清扫刷余量"),
            ("zhimi.vacuum.w2max", "1", 13, 2) => ("vacuum:0000A006",format!("urn:zhimi-spec:service:brush-cleaner:00007804:{tag}:1"),format!("urn:zhimi-spec:property:brush-life-level:00000002:{tag}:1"),"uint8","清扫刷余量"),
            ("zhimi.vacuum.r5", "1", 13, 2)
            | ("zhimi.vacuum.r5l", "1", 13, 2) => ("vacuum:0000A006",format!("urn:zhimi-spec:service:brush-cleaner:00007807:{tag}:1"),format!("urn:zhimi-spec:property:brush-life-level:00000002:{tag}:1"),"uint8","清扫刷余量"),
            ("gdyimu.vacuum.g1m", "1", 14, 1) => ("vacuum:0000A006",format!("urn:gdyimu-spec:service:brush-cleaner:00007807:{tag}:1"),format!("urn:gdyimu-spec:property:brush-life-level:00000001:{tag}:1"),"uint8","主刷余量"),
            ("zhimi.vacuum.w2lite", "1", 14, 1) => ("vacuum:0000A006",format!("urn:miot-spec-v2:service:sensor-clean-alert:000078C3:{tag}:1"),format!("urn:miot-spec-v2:property:sensor-clean-alert-life-level:00000177:{tag}:1"),"uint8","传感器清洁周期余量"),
            ("zhimi.vacuum.ga1", "1", 14, 1)
            | ("zhimi.vacuum.hd1", "1" | "2", 14, 1) => ("vacuum:0000A006",format!("urn:zhimi-spec:service:brush-cleaner:00007808:{tag}:1"),format!("urn:zhimi-spec:property:brush-life-level:00000001:{tag}:1"),"uint8","主刷余量"),
            ("gdyimu.vacuum.g1m", "1", 15, 1) => ("vacuum:0000A006",format!("urn:gdyimu-spec:service:side-brush-cleaner:00007808:{tag}:1"),format!("urn:gdyimu-spec:property:brush-life-level:00000001:{tag}:1"),"uint8","边刷余量"),
            ("zhimi.vacuum.ga1", "1", 15, 1)
            | ("zhimi.vacuum.hd1", "1" | "2", 15, 1) => ("vacuum:0000A006",format!("urn:zhimi-spec:service:brush-cleaner:00007809:{tag}:1"),format!("urn:zhimi-spec:property:brush-life-level:00000001:{tag}:1"),"uint8","边刷余量"),
            ("roidmi.vacuum.v66", "1" | "2" | "3" | "4", 16, 2) => ("vacuum:0000A006",format!("urn:roidmi-spec:service:mop:00007804:{tag}:1"),format!("urn:roidmi-spec:property:mop-life-level:00000002:{tag}:1"),"uint8","拖布余量"),
            ("zhimi.vacuum.w2", "1", 16, 2)
            | ("zhimi.vacuum.w2max", "1", 16, 2) => ("vacuum:0000A006",format!("urn:zhimi-spec:service:brush-cleaner:00007807:{tag}:1"),format!("urn:zhimi-spec:property:brush-life-level:00000002:{tag}:1"),"uint8","拖布余量"),
            ("dreame.vacuum.p2114a", "1", 18, 1)
            | ("dreame.vacuum.p2114o", "1", 18, 1)
            | ("dreame.vacuum.r2104", "1" | "2", 18, 1)
            | ("dreame.vacuum.r2210", "1", 18, 1)
            | ("dreame.vacuum.r2211o", "1", 18, 1)
            | ("dreame.vacuum.r2215", "1" | "2", 18, 1)
            | ("dreame.vacuum.r2228", "1", 18, 1)
            | ("dreame.vacuum.r2228o", "1", 18, 1)
            | ("dreame.vacuum.r2228z", "1", 18, 1)
            | ("dreame.vacuum.r2232a", "1", 18, 1)
            | ("dreame.vacuum.r2232c", "1", 18, 1)
            | ("dreame.vacuum.r2233", "1", 18, 1)
            | ("dreame.vacuum.r2235", "1", 18, 1)
            | ("dreame.vacuum.r2246", "1", 18, 1)
            | ("dreame.vacuum.r2247", "1", 18, 1)
            | ("dreame.vacuum.r2251o", "1", 18, 1)
            | ("dreame.vacuum.r2254", "1" | "2" | "3", 18, 1) => ("vacuum:0000A006",format!("urn:dreame-spec:service:mop:0000780c:{tag}:1"),format!("urn:dreame-spec:property:mop-life-level:00000001:{tag}:1"),"uint8","拖布余量"),
            ("dreame.vacuum.r2215", "1" | "2", 19, 2)
            | ("dreame.vacuum.r2228o", "1", 19, 2)
            | ("dreame.vacuum.r2228z", "1", 19, 2)
            | ("dreame.vacuum.r2232a", "1", 19, 2)
            | ("dreame.vacuum.r2232c", "1", 19, 2)
            | ("dreame.vacuum.r2233", "1", 19, 2)
            | ("dreame.vacuum.r2235", "1", 19, 2)
            | ("dreame.vacuum.r2246", "1", 19, 2)
            | ("dreame.vacuum.r2247", "1", 19, 2) => ("vacuum:0000A006",format!("urn:dreame-spec:service:silver-ion:0000780d:{tag}:1"),format!("urn:dreame-spec:property:silverion-life-level:00000002:{tag}:1"),"uint8","银离子模块余量"),
            ("xiaomi.vacuum.pv11cn", "1" | "2", 24, 1)
            | ("xiaomi.vacuum.pv11gl", "1", 24, 1)
            | ("xiaomi.vacuum.pv21cn", "1" | "2", 24, 1)
            | ("xiaomi.vacuum.pv21gl", "1" | "2", 24, 1)
            | ("xiaomi.vacuum.pv32cn", "1" | "2", 24, 1)
            | ("xiaomi.vacuum.pv32gl", "1" | "2", 24, 1)
            | ("xiaomi.vacuum.qv12cn", "1", 24, 1)
            | ("xiaomi.vacuum.qv12gl", "1", 24, 1)
            | ("xiaomi.vacuum.qv41cn", "1", 24, 1)
            | ("xiaomi.vacuum.qv41gl", "1", 24, 1)
            | ("xiaomi.vacuum.qv42gl", "1", 24, 1) => ("vacuum:0000A006",format!("urn:miot-spec-v2:service:roller:00007947:{tag}:1"),format!("urn:miot-spec-v2:property:roller-life-level:000005F6:{tag}:1"),"uint8","滚筒余量"),
            ("yimilx.ysj.yc1w", "1", 3, 4)
            | ("yimilx.ysj.yc1w2", "1", 3, 4)
            | ("yimilx.ysj.yc2w", "1", 3, 4)
            | ("yimilx.ysj.yc2w2", "1", 3, 4)
            | ("yimilx.ysj.yc3", "1", 3, 4) => ("water-dispenser:0000A0A1",format!("urn:yimilx-spec:service:custom:00007801:{tag}:1"),format!("urn:yimilx-spec:property:water-shortage:00000004:{tag}:1"),"bool","水箱缺水"),
            ("yimilx.ysj.yc1w", "1", 3, 8)
            | ("yimilx.ysj.yc1w2", "1", 3, 8)
            | ("yimilx.ysj.yc2w", "1", 3, 8)
            | ("yimilx.ysj.yc2w2", "1", 3, 8)
            | ("yimilx.ysj.yc3", "1", 3, 8) => ("water-dispenser:0000A0A1",format!("urn:yimilx-spec:service:custom:00007801:{tag}:1"),format!("urn:yimilx-spec:property:ice-water-shortage:00000008:{tag}:1"),"bool","冰胆缺水"),
            ("yunmi.ysj.x1", "1", 18, 1) => ("water-dispenser:0000A0A1",format!("urn:yunmi-spec:service:auto-scene:0000780a:{tag}:1"),format!("urn:yunmi-spec:property:water-shortage:00000001:{tag}:1"),"bool","水箱缺水"),
            ("xiaomi.waterheater.ym11", "1" | "2", 2, 15) => ("water-heater:0000A02A",format!("urn:miot-spec-v2:service:water-heater:0000783E:{tag}:1"),format!("urn:miot-spec-v2:property:water-shortage-status:00000366:{tag}:1"),"bool","缺水"),
            ("yunmi.waterpuri.x13", "1", 18, 1) => ("water-purifier:0000A013",format!("urn:yunmi-spec:service:auto-scene:0000780a:{tag}:1"),format!("urn:yunmi-spec:property:water-shortage:00000001:{tag}:1"),"bool","水箱缺水"),
            _=>continue,
        };
        if family!=device || s["type"]!=service || p["type"]!=property || p["format"]!=fmt
            || unique(s,"properties",i).is_none() || !list(p,"access").contains(&json!("notify"))
            || list(p,"access").contains(&json!("write")) {continue;}
        if fmt=="bool"{
            // Prefer the original event or fault switch over a duplicate fallback.
            if out.iter().any(|v|v.label==label){continue;}
            out.push(signal(si,i,"yes",label,Kind::State(vec![json!(true)],vec![json!(false)])));
        }else if p["unit"]=="percentage" && p["value-range"]==json!([0,100,1]){
            let mut item=signal(si,i,"limit",label,Kind::Threshold(2.0));
            item.unit="%".into();
            item.range=Some([0.,100.]);
            item.low=Some(15.);
            out.push(item);
        }
    }
}
