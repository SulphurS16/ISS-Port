//! Programs and pipelines.

use super::resources::{compare, vk_format};
use super::{Garbage, Gpu, err};
use crate::{Blend, Format, FormatClass, PipelineDesc, Topology};
use ash::vk;
use std::sync::Arc;

pub struct Module {
    gpu: &'static Gpu,
    pub(crate) raw: vk::ShaderModule,
    /// A number of its words: the same in every run.
    key: u64,
}

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: pipelines don't need their modules once made.
        unsafe { self.gpu.dev.destroy_shader_module(self.raw, None) };
    }
}

pub struct Pipeline {
    gpu: &'static Gpu,
    pub(crate) raw: vk::Pipeline,
    pub(crate) compute: bool,
    /// What it was joined from: the interface has that live as long.
    parts: Vec<Arc<Part>>,
    name: Option<Vec<u8>>,
}
impl Pipeline {
    /// What its compiled form is kept by (`binary`): with it the next run makes it without its program. None: it isn't kept.
    pub fn name(&self) -> Option<&[u8]> {
        self.name.as_deref()
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.gpu.retire(Garbage::Pipeline(self.raw, std::mem::take(&mut self.parts)));
    }
}

/// A part of pipelines, made before what it is joined with is known (`Caps::parts`).
pub struct Part {
    gpu: &'static Gpu,
    raw: vk::Pipeline,
    name: Option<Vec<u8>>,
}
impl Part {
    /// As `Pipeline::name`.
    pub fn name(&self) -> Option<&[u8]> {
        self.name.as_deref()
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        // SAFETY: pipelines joined from it hold it; none is ever recorded itself.
        unsafe { self.gpu.dev.destroy_pipeline(self.raw, None) };
    }
}

type Lib = vk::GraphicsPipelineLibraryFlagsEXT;

fn factor(f: u8) -> vk::BlendFactor {
    use vk::BlendFactor as F;
    match f {
        1 => F::ZERO,
        2 => F::ONE,
        3 => F::SRC_COLOR,
        4 => F::ONE_MINUS_SRC_COLOR,
        5 => F::SRC_ALPHA,
        6 => F::ONE_MINUS_SRC_ALPHA,
        7 => F::DST_ALPHA,
        8 => F::ONE_MINUS_DST_ALPHA,
        9 => F::DST_COLOR,
        10 => F::ONE_MINUS_DST_COLOR,
        11 => F::SRC_ALPHA_SATURATE,
        14 => F::CONSTANT_COLOR,
        15 => F::ONE_MINUS_CONSTANT_COLOR,
        16 => F::SRC1_COLOR,
        17 => F::ONE_MINUS_SRC1_COLOR,
        18 => F::SRC1_ALPHA,
        19 => F::ONE_MINUS_SRC1_ALPHA,
        20 => F::CONSTANT_ALPHA,
        21 => F::ONE_MINUS_CONSTANT_ALPHA,
        _ => F::ONE,
    }
}

pub(crate) fn topology(t: Topology) -> vk::PrimitiveTopology {
    match t {
        Topology::Points => vk::PrimitiveTopology::POINT_LIST,
        Topology::Lines => vk::PrimitiveTopology::LINE_LIST,
        Topology::LineStrip => vk::PrimitiveTopology::LINE_STRIP,
        Topology::Triangles => vk::PrimitiveTopology::TRIANGLE_LIST,
        Topology::TriangleStrip => vk::PrimitiveTopology::TRIANGLE_STRIP,
        Topology::TriangleFan => vk::PrimitiveTopology::TRIANGLE_FAN,
    }
}

fn operation(o: u8) -> vk::BlendOp {
    match o {
        2 => vk::BlendOp::SUBTRACT,
        3 => vk::BlendOp::REVERSE_SUBTRACT,
        4 => vk::BlendOp::MIN,
        5 => vk::BlendOp::MAX,
        _ => vk::BlendOp::ADD,
    }
}

fn blend(b: &Blend) -> vk::PipelineColorBlendAttachmentState {
    vk::PipelineColorBlendAttachmentState {
        blend_enable: b.enable as u32,
        src_color_blend_factor: factor(b.color[0]),
        dst_color_blend_factor: factor(b.color[1]),
        color_blend_op: operation(b.color[2]),
        src_alpha_blend_factor: factor(b.alpha[0]),
        dst_alpha_blend_factor: factor(b.alpha[1]),
        alpha_blend_op: operation(b.alpha[2]),
        color_write_mask: vk::ColorComponentFlags::from_raw(b.mask as u32 & 15),
    }
}

impl Gpu {
    pub fn module(&'static self, spirv: &[u32]) -> Result<Module, String> {
        // `GPU_COLD=1`: as on a first start. No cache, the driver's own included, knows these words (the third one says which
        // tool made them, nothing else).
        static COLD: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
        let key = number(spirv.iter().map(|w| *w as u64));
        let cold = COLD.get_or_init(|| std::env::var("GPU_COLD").is_ok_and(|v| v == "1").then(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs() as u32)));
        let mut marked = Vec::new();
        let spirv = match cold {
            Some(n) if spirv.len() > 5 => {
                marked.extend_from_slice(spirv);
                marked[2] = *n;
                &marked[..]
            }
            _ => spirv,
        };
        // SAFETY: the words come from this port's own translators, checked by the validator in development.
        let raw = err("program", unsafe { self.dev.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(spirv), None) })?;
        Ok(Module { gpu: self, raw, key })
    }

    /// `lanes`: how many have to run together (0: whatever the device likes).
    pub fn compute(&'static self, m: &Module, lanes: u32) -> Result<Pipeline, String> {
        self.compute_of(m.raw, number([m.key, 1, lanes as u64]), lanes, None)
    }
    /// The pipeline of that name (`Pipeline::name`) out of its kept form, without its program. None: it isn't kept (any more).
    pub fn compute_known(&'static self, name: &[u8], lanes: u32) -> Option<Pipeline> {
        self.binaries.as_ref()?;
        self.compute_of(vk::ShaderModule::null(), 0, lanes, Some(name)).ok()
    }
    /// `ours`: the port's own number for it, 0: only taken out of its kept form.
    fn compute_of(&'static self, module: vk::ShaderModule, ours: u64, lanes: u32, known: Option<&[u8]>) -> Result<Pipeline, String> {
        let mut size = vk::PipelineShaderStageRequiredSubgroupSizeCreateInfo::default().required_subgroup_size(lanes);
        let mut stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(module).name(c"main");
        if lanes != 0 && self.caps.lanes.0 != self.caps.lanes.1 && (self.caps.lanes.0..=self.caps.lanes.1).contains(&lanes) {
            stage = stage.push_next(&mut size);
        }
        let mut info = vk::ComputePipelineCreateInfo::default().stage(stage).layout(self.layout);
        let at: *mut vk::ComputePipelineCreateInfo = &mut info;
        // SAFETY: the create info above.
        let next = unsafe { &raw mut (*at).p_next };
        let mut run = move |extra: u64, cache: vk::PipelineCache| {
            // SAFETY: the create info above, alive through the call.
            let mut i = unsafe { *at };
            let mut f2 = vk::PipelineCreateFlags2CreateInfoKHR::default().flags(vk::PipelineCreateFlags2KHR::from_raw(i.flags.as_raw() as u64 | extra));
            if extra != 0 {
                f2.p_next = i.p_next;
                i.p_next = &f2 as *const _ as *const std::ffi::c_void;
            }
            // SAFETY: plain object creation.
            self.compiled(ours, || unsafe { self.dev.create_compute_pipelines(cache, &[i], None) }.map(|p| p[0]).map_err(|e| e.1))
        };
        // SAFETY: as above.
        let (raw, name) = unsafe { self.kept_or_made(ours, at as *const std::ffi::c_void, next, known, &mut run) }.map_err(|e| format!("compute pipeline: {}", why(e)))?;
        Ok(Pipeline { gpu: self, raw, compute: true, parts: vec![], name })
    }
    /// `f` asks the driver to compile the pipeline the port knows by `ours`; 0: only to take what was kept of one. (What the driver crashes in is left out: `guard`.)
    fn compiled(&self, ours: u64, f: impl FnOnce() -> Result<vk::Pipeline, vk::Result>) -> Result<vk::Pipeline, vk::Result> {
        if ours == 0 {
            return f();
        }
        self.guard.run(ours, f).map_err(|b| match b {
            crate::guard::Broken::Refused(e) => e,
            crate::guard::Broken::Crashed => CRASHED,
        })
    }
    /// A pipeline by its name, or made and kept: with its name.
    ///
    /// # Safety
    /// As `Binaries::made`.
    unsafe fn kept_or_made(
        &self, ours: u64, info: *const std::ffi::c_void, next: *mut *const std::ffi::c_void, known: Option<&[u8]>, run: &mut dyn FnMut(u64, vk::PipelineCache) -> Result<vk::Pipeline, vk::Result>,
    ) -> Result<(vk::Pipeline, Option<Vec<u8>>), vk::Result> {
        let none = vk::PipelineCache::null();
        match (&self.binaries, &self.apart, known) {
            // SAFETY: the caller's promise.
            (Some(b), _, Some(k)) => unsafe { b.known(k, next, &mut |x| run(x, none)) }.map(|p| (p, Some(k.to_vec()))).ok_or(vk::Result::PIPELINE_COMPILE_REQUIRED),
            // SAFETY: the caller's promise.
            (Some(b), _, None) => unsafe { b.made(info, next, &mut |x| run(x, none)) },
            // (By its name alone none can be made from the driver's cache: that wants its programs.)
            (None, _, Some(_)) => Err(vk::Result::PIPELINE_COMPILE_REQUIRED),
            (None, Some(a), None) if ours != 0 => a.made(ours, &mut |c| run(0, c)),
            (None, _, None) => run(0, if self.apart.is_some() { none } else { self.cache }).map(|p| (p, None)),
        }
    }

    /// A whole pipeline, made in one piece.
    pub fn graphics(&'static self, d: &PipelineDesc) -> Result<Pipeline, String> {
        let (raw, name) = self.make(d, None, None)?;
        Ok(Pipeline { gpu: self, raw, compute: false, parts: vec![], name })
    }

    /// The topology, made ready for pipelines to be joined from parts (programs fetch their vertices themselves).
    pub fn part_input(&'static self, d: &PipelineDesc) -> Result<Part, String> {
        self.part(d, Lib::VERTEX_INPUT_INTERFACE, None)
    }
    /// The programs before the rasterizer, with the size of patches, wireframe and the clamping of depth.
    pub fn part_front(&'static self, d: &PipelineDesc) -> Result<Part, String> {
        self.part(d, Lib::PRE_RASTERIZATION_SHADERS, None)
    }
    /// The pixel program (or that there is none).
    pub fn part_pixel(&'static self, d: &PipelineDesc) -> Result<Part, String> {
        self.part(d, Lib::FRAGMENT_SHADER, None)
    }
    /// The targets' formats, samples and blending.
    pub fn part_output(&'static self, d: &PipelineDesc) -> Result<Part, String> {
        self.part(d, Lib::FRAGMENT_OUTPUT_INTERFACE, None)
    }
    /// The part of that name (`Part::name`) of a vertex or a pixel program, out of its kept form, without its program: `d` names none. None: it isn't kept.
    pub fn part_known(&'static self, name: &[u8], d: &PipelineDesc, pixel: bool) -> Option<Part> {
        self.binaries.as_ref()?;
        self.part(d, if pixel { Lib::FRAGMENT_SHADER } else { Lib::PRE_RASTERIZATION_SHADERS }, Some(name)).ok()
    }
    fn part(&'static self, d: &PipelineDesc, l: Lib, known: Option<&[u8]>) -> Result<Part, String> {
        let (raw, name) = self.make(d, Some(l), known)?;
        Ok(Part { gpu: self, raw, name })
    }
    /// One pipeline of the four kinds of part, there at once. (Not kept in the cache for the next run: joining again costs
    /// microseconds, and with every pipeline joined the cache grew to gigabytes.)
    pub fn join(&'static self, parts: [Arc<Part>; 4]) -> Result<Pipeline, String> {
        let raw = parts.each_ref().map(|p| p.raw);
        let mut l = vk::PipelineLibraryCreateInfoKHR::default().libraries(&raw);
        let info = [vk::GraphicsPipelineCreateInfo::default().layout(self.layout).flags(self.looped()).push_next(&mut l)];
        // (Nothing is compiled here, but a driver can crash in it all the same: NVIDIA's 621.40 did in the owner's First Light port, bf87845.)
        let made = crate::guard::call(|| {
            crate::guard::may_break();
            // SAFETY: plain object creation.
            unsafe { self.dev.create_graphics_pipelines(vk::PipelineCache::null(), &info, None) }
        });
        let p = made.ok_or("joined pipeline: the driver crashes in it")?.map_err(|e| format!("joined pipeline: {}", e.1))?;
        Ok(Pipeline { gpu: self, raw: p[0], compute: false, parts: parts.into(), name: None })
    }

    /// That a pipeline's draws may read what they draw to, where they can't be told one by one.
    fn looped(&self) -> vk::PipelineCreateFlags {
        if self.caps.loops && !self.caps.loops_told {
            vk::PipelineCreateFlags::COLOR_ATTACHMENT_FEEDBACK_LOOP_EXT | vk::PipelineCreateFlags::DEPTH_STENCIL_ATTACHMENT_FEEDBACK_LOOP_EXT
        } else {
            vk::PipelineCreateFlags::empty()
        }
    }

    /// `part`: which part alone, None for a whole pipeline. What doesn't belong to a part is ignored by the interface's rules.
    /// `known`: by its name, one part with its one program.
    fn make(&self, d: &PipelineDesc, part: Option<Lib>, known: Option<&[u8]>) -> Result<(vk::Pipeline, Option<Vec<u8>>), String> {
        let has = |l: Lib| part.is_none_or(|p| p == l);
        let mut stages = Vec::new();
        // (The programs' specialization constants, where values are given: one word each, numbered from 0.)
        let most = d.constants.iter().map(|c| c.len()).max().unwrap_or(0) as u32;
        let entries: Vec<_> = (0..most).map(|i| vk::SpecializationMapEntry { constant_id: i, offset: 4 * i, size: 4 }).collect();
        let words = d.constants.map(|c| c.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>());
        let constants = [0, 1].map(|i| vk::SpecializationInfo::default().map_entries(&entries[..d.constants[i].len()]).data(&words[i]));
        for (i, (m, s, of)) in [
            (d.vertex, vk::ShaderStageFlags::VERTEX, Lib::PRE_RASTERIZATION_SHADERS),
            (d.pixel, vk::ShaderStageFlags::FRAGMENT, Lib::FRAGMENT_SHADER),
        ]
        .into_iter()
        .enumerate()
        {
            let raw = m.map(|m| m.raw).or(known.map(|_| vk::ShaderModule::null()));
            if let (Some(raw), true) = (raw, has(of)) {
                let x = vk::PipelineShaderStageCreateInfo::default().stage(s).module(raw).name(c"main");
                stages.push(if words[i].is_empty() { x } else { x.specialization_info(&constants[i]) });
            }
        }
        let vi = vk::PipelineVertexInputStateCreateInfo::default();
        let ia = vk::PipelineInputAssemblyStateCreateInfo::default().topology(topology(d.topology));
        let vp = vk::PipelineViewportStateCreateInfo::default();
        let rs = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(if d.wireframe && self.caps.wide_fill { vk::PolygonMode::LINE } else { vk::PolygonMode::FILL })
            .depth_clamp_enable(d.clamp_depth)
            .rasterizer_discard_enable(d.undrawn)
            .line_width(1.0);
        let ms = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::from_raw(d.samples.max(1) as u32)).alpha_to_coverage_enable(d.alpha_to_coverage);
        let ds = vk::PipelineDepthStencilStateCreateInfo::default().max_depth_bounds(1.0);
        let n = d.colors.iter().rposition(|f| *f != Format::NONE).map_or(0, |i| i + 1);
        let formats: Vec<_> = d.colors[..n].iter().map(|&f| vk_format(f)).collect();
        let blends: Vec<_> = (0..n).map(|i| if d.colors[i] == Format::NONE { Default::default() } else { blend(&d.blend[i]) }).collect();
        let cb = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blends);
        use vk::DynamicState as D;
        let dynamic = [
            D::VIEWPORT_WITH_COUNT,
            D::SCISSOR_WITH_COUNT,
            D::CULL_MODE,
            D::FRONT_FACE,
            D::PRIMITIVE_TOPOLOGY,
            D::DEPTH_TEST_ENABLE,
            D::DEPTH_WRITE_ENABLE,
            D::DEPTH_COMPARE_OP,
            D::STENCIL_TEST_ENABLE,
            D::STENCIL_OP,
            D::STENCIL_COMPARE_MASK,
            D::STENCIL_WRITE_MASK,
            D::STENCIL_REFERENCE,
            D::DEPTH_BIAS_ENABLE,
            D::DEPTH_BIAS,
            D::BLEND_CONSTANTS,
        ];
        // (The last few only where the device has them.)
        let dynamic: Vec<_> = dynamic.into_iter().chain(self.caps.dynamic_clamp.then_some(D::DEPTH_CLAMP_ENABLE_EXT)).chain(self.caps.depth_bounds.then_some([D::DEPTH_BOUNDS_TEST_ENABLE, D::DEPTH_BOUNDS]).into_iter().flatten()).chain(self.caps.loops_told.then_some(D::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT)).collect();
        let dy = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic);
        let depth = vk_format(d.depth);
        let stencil = if d.depth.class() == FormatClass::DepthStencil { depth } else { vk::Format::UNDEFINED };
        let mut ri = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats).depth_attachment_format(depth).stencil_attachment_format(stencil);
        let mut lib = vk::GraphicsPipelineLibraryCreateInfoEXT::default().flags(part.unwrap_or_default());
        let mut info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vi)
            .input_assembly_state(&ia)
            .viewport_state(&vp)
            .rasterization_state(&rs)
            .multisample_state(&ms)
            .depth_stencil_state(&ds)
            .color_blend_state(&cb)
            .dynamic_state(&dy)
            .layout(self.layout)
            .flags(self.looped())
            .push_next(&mut ri);
        // (Each triangle's word takes the place of the pipeline's own; of that and the pass's image the smaller block counts.)
        let mut rate = vk::PipelineFragmentShadingRateStateCreateInfoKHR::default().fragment_size(vk::Extent2D { width: 1, height: 1 }).combiner_ops([vk::FragmentShadingRateCombinerOpKHR::REPLACE, vk::FragmentShadingRateCombinerOpKHR::MIN]);
        let coarse = if d.coarse && self.caps.coarse > 0 { vk::PipelineCreateFlags::RENDERING_FRAGMENT_SHADING_RATE_ATTACHMENT_KHR } else { vk::PipelineCreateFlags::empty() };
        if !coarse.is_empty() {
            info = info.flags(self.looped() | coarse).push_next(&mut rate);
        }
        if part.is_some() {
            // (Joined without link-time optimization only: nothing more is kept for it.)
            info = info.flags(vk::PipelineCreateFlags::LIBRARY_KHR | self.looped() | coarse).push_next(&mut lib);
        }
        // (The two parts without programs have nothing a compiler could stumble over.)
        let plain = part.is_some_and(|p| p == Lib::VERTEX_INPUT_INTERFACE || p == Lib::FRAGMENT_OUTPUT_INTERFACE);
        let ours = if known.is_some() || plain { 0 } else { of_a_pipeline(d, part) };
        let at: *mut vk::GraphicsPipelineCreateInfo = &mut info;
        // SAFETY: the create info above.
        let next = unsafe { &raw mut (*at).p_next };
        let mut run = move |extra: u64, cache: vk::PipelineCache| {
            // SAFETY: the create info above, alive through the call.
            let mut i = unsafe { *at };
            let mut f2 = vk::PipelineCreateFlags2CreateInfoKHR::default().flags(vk::PipelineCreateFlags2KHR::from_raw(i.flags.as_raw() as u64 | extra));
            if extra != 0 {
                f2.p_next = i.p_next;
                i.p_next = &f2 as *const _ as *const std::ffi::c_void;
            }
            // SAFETY: plain object creation.
            self.compiled(ours, || unsafe { self.dev.create_graphics_pipelines(cache, &[i], None) }.map(|p| p[0]).map_err(|e| e.1))
        };
        // SAFETY: as above.
        unsafe { self.kept_or_made(ours, at as *const std::ffi::c_void, next, known, &mut run) }.map_err(|e| format!("{}: {}", if part.is_some() { "part of a pipeline" } else { "pipeline" }, why(e)))
    }
}

/// What stands for a crash of the driver among its own answers.
const CRASHED: vk::Result = vk::Result::ERROR_INVALID_SHADER_NV;
fn why(e: vk::Result) -> String {
    if e == CRASHED { "the driver crashes in it".into() } else { e.to_string() }
}
/// One number for many, the same in every run.
fn number(l: impl IntoIterator<Item = u64>) -> u64 {
    l.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, w| (h ^ w).wrapping_mul(0x100_0000_01b3))
}
/// Of a pipeline, or a part of one: its programs and all of its state that part has to do with.
fn of_a_pipeline(d: &PipelineDesc, part: Option<Lib>) -> u64 {
    let has = |l: Lib| part.is_none_or(|p| p == l);
    let mut w = vec![2, part.map_or(0, |p| p.as_raw() as u64), d.samples as u64, d.alpha_to_coverage as u64];
    if d.coarse {
        w.push(1);
    }
    if has(Lib::PRE_RASTERIZATION_SHADERS) {
        w.extend([d.vertex.map_or(0, |m| m.key), d.wireframe as u64 | (d.clamp_depth as u64) << 1 | (d.undrawn as u64) << 2, topology(d.topology).as_raw() as u64]);
        w.extend(d.constants[0].iter().map(|x| *x as u64));
    }
    if has(Lib::FRAGMENT_SHADER) {
        w.push(d.pixel.map_or(0, |m| m.key));
        w.extend(d.constants[1].iter().map(|x| *x as u64));
    }
    if part.is_none() {
        w.push(d.depth.0 as u64);
        w.extend(d.colors.iter().map(|f| f.0 as u64));
        w.extend(format!("{:?}", d.blend).bytes().map(|b| b as u64));
    }
    number(w)
}

pub(crate) fn stencil_op(o: u8) -> vk::StencilOp {
    use vk::StencilOp as S;
    // Direct3D 11's order, less one.
    [S::KEEP, S::ZERO, S::REPLACE, S::INCREMENT_AND_CLAMP, S::DECREMENT_AND_CLAMP, S::INVERT, S::INCREMENT_AND_WRAP, S::DECREMENT_AND_WRAP][o as usize & 7]
}

pub(crate) fn compare_index(i: u8) -> vk::CompareOp {
    compare(crate::Compare::from_index(i as u32))
}
