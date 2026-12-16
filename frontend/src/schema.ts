import z from "zod";

export const Param = z.object({
    id: z.number(),
    name: z.string(),
})
export type Param = z.infer<typeof Param>

export const CanParam = z.object({
    id: z.number(),
    name: z.string().nullable(),
})
export type CanParam = z.infer<typeof CanParam>

export const CanDevice = z.object({
    id: z.number(),
    name: z.string().nullable(),
})
export type CanDevice = z.infer<typeof CanDevice>

export const Device = z.object({
    id: z.number(),
    name: z.string().optional(),
})
export type Device = z.infer<typeof Device>

export const MessageType = z.enum([
    "Request",
    "Response",
    "Set",
    "Ping",
    "Pong",
    "Other"
])
export type MessageType = z.infer<typeof MessageType>

export const Time = z.object({
    hour: z.number(),
    minute: z.number(),
})
export type Time = z.infer<typeof Time>

export const Value = z.union([
    z.object({
        Bool: z.boolean().nullable(),
    }),
    z.object({
        I8: z.number(),
    }),
    z.object({
        I16: z.number(),
    }),
    z.object({
        U16: z.number(),
    }),
    z.object({
        I32: z.number(),
    }),
    z.object({
        // FIXME convert to BigDecimal?
        Dec: z.string(),
    }),
    z.object({
        Enum8: z.tuple([z.number(), z.string().nullable()]),
    }),
    z.object({
        Enum16: z.tuple([z.number(), z.string().nullable()]),
    }),
    z.object({
        Time: Time
    }),
    z.object({
        TimeRange: z.object({
            start: Time,
            end: Time,
        })
    }),
]).nullable();
export type Value = z.infer<typeof Value>

export const ParamValue = z.union([
    // at: when the gateway got the value, in ms since 1970; raw: its two data bytes as the bus carried them
    z.object({ Value: Value, at: z.number(), raw: z.array(z.number()) }),
    z.literal("Loading"),
    z.literal("NoAnswer"),
])
export type ParamValue = z.infer<typeof ParamValue>

export const CanMessage = z.object({
    raw: z.array(z.number()),
    sender: CanDevice,
    receiver: CanDevice,
    type: MessageType,
    param: CanParam,
    value: Value.optional(),
})
export type CanMessage = z.infer<typeof CanMessage>


export const ParamMessage = z.object({
    device: Device,
    param: Param,
    value: ParamValue,
})
export type ParamMessage = z.infer<typeof ParamMessage>


export const ParamsMessage = z.record(z.string(), z.record(z.string(), ParamValue))
export type ParamsMessage = z.infer<typeof ParamsMessage>

export const DeviceStatus = z.enum(["found", "lost", "missing", "not_scanned"])
export type DeviceStatus = z.infer<typeof DeviceStatus>

export const ScannedDevice = z.object({
    device: z.object({ id: z.number(), name: z.string() }),
    status: DeviceStatus,
    module_id: z.number().nullable(),
    sw_version: z.string().nullable(),
    params: z.number(),
    active: z.boolean(),
})
export type ScannedDevice = z.infer<typeof ScannedDevice>

export const ScanState = z.object({
    scanning: z.boolean(),
    finished_at: z.number().nullable(),
    devices: z.array(ScannedDevice),
})
export type ScanState = z.infer<typeof ScanState>
