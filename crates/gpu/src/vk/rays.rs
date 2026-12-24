//! Triangles sorted for rays (`Caps::rays`): a bottom tree holds triangles, a top tree places bottom trees in the world. Programs find a top tree by its
//! address. (From the owner's First Light port, `crates/gpu/src/vk/rays.rs`, 143a4ae, which has it after Bloodborne's.)

use super::resources::Buffer;
use super::{Commands, Garbage, Gpu, err};
use ash::vk;

/// Triangles in a buffer, by its address: their corners one after another, three floats each.
#[derive(Clone, Copy, Debug)]
pub struct Triangles {
    pub corners: u64,
    pub count: u32,
    /// Nothing shines through: rays don't ask their program about them.
    pub opaque: bool,
}

pub struct Tree {
    gpu: &'static Gpu,
    raw: vk::AccelerationStructureKHR,
    /// What it lies in.
    _memory: Buffer,
    pub address: u64,
    pub size: u64,
}
// SAFETY: a handle, used by whoever holds it.
unsafe impl Send for Tree {}
unsafe impl Sync for Tree {}

impl Drop for Tree {
    fn drop(&mut self) {
        self.gpu.retire(Garbage::Tree(self.raw));
    }
}

/// What a build needs: the tree's size and that of the memory to work in (from an address that is a multiple of `Caps::scratch_align`).
#[derive(Clone, Copy, Debug, Default)]
pub struct TreeSize {
    pub tree: u64,
    pub scratch: u64,
}

fn triangles(t: &Triangles) -> vk::AccelerationStructureGeometryKHR<'static> {
    let data = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
        .vertex_format(vk::Format::R32G32B32_SFLOAT)
        .vertex_data(vk::DeviceOrHostAddressConstKHR { device_address: t.corners })
        .vertex_stride(12)
        .max_vertex((t.count * 3).max(1) - 1)
        .index_type(vk::IndexType::NONE_KHR);
    // (Each triangle at most once to the program: what shines through is counted.)
    let f = if t.opaque { vk::GeometryFlagsKHR::OPAQUE } else { vk::GeometryFlagsKHR::NO_DUPLICATE_ANY_HIT_INVOCATION };
    vk::AccelerationStructureGeometryKHR::default().geometry_type(vk::GeometryTypeKHR::TRIANGLES).geometry(vk::AccelerationStructureGeometryDataKHR { triangles: data }).flags(f)
}
fn places(address: u64) -> vk::AccelerationStructureGeometryKHR<'static> {
    let data = vk::AccelerationStructureGeometryInstancesDataKHR::default().data(vk::DeviceOrHostAddressConstKHR { device_address: address });
    vk::AccelerationStructureGeometryKHR::default().geometry_type(vk::GeometryTypeKHR::INSTANCES).geometry(vk::AccelerationStructureGeometryDataKHR { instances: data })
}
/// Trees are built anew for each frame: quickly rather than well.
const QUICK: vk::BuildAccelerationStructureFlagsKHR = vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_BUILD;
const BOTTOM: vk::AccelerationStructureTypeKHR = vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL;
const TOP: vk::AccelerationStructureTypeKHR = vk::AccelerationStructureTypeKHR::TOP_LEVEL;

/// A place in a top tree, as the interface has it: the tree at `address`, where it is.
pub fn place(address: u64) -> [u32; 16] {
    let one = 1f32.to_bits();
    let mut w = [0; 16];
    (w[0], w[5], w[10]) = (one, one, one);
    w[12] = 0xFF << 24;
    // (Triangles are met from both sides.)
    w[13] = 1 << 24;
    (w[14], w[15]) = (address as u32, (address >> 32) as u32);
    w
}

impl Gpu {
    fn sizes(&self, ty: vk::AccelerationStructureTypeKHR, g: &[vk::AccelerationStructureGeometryKHR], n: &[u32]) -> TreeSize {
        let info = vk::AccelerationStructureBuildGeometryInfoKHR::default().ty(ty).flags(QUICK).mode(vk::BuildAccelerationStructureModeKHR::BUILD).geometries(g);
        let mut s = vk::AccelerationStructureBuildSizesInfoKHR::default();
        // SAFETY: only descriptions are read, not what the addresses name.
        unsafe { self.trees.get_acceleration_structure_build_sizes(vk::AccelerationStructureBuildTypeKHR::DEVICE, &info, n, &mut s) };
        TreeSize { tree: s.acceleration_structure_size, scratch: s.build_scratch_size }
    }
    pub fn size_of(&self, l: &[Triangles]) -> TreeSize {
        let g: Vec<_> = l.iter().map(triangles).collect();
        let n: Vec<u32> = l.iter().map(|t| t.count).collect();
        self.sizes(BOTTOM, &g, &n)
    }
    /// For a top tree of at most so many places.
    pub fn size_of_top(&self, most: u32) -> TreeSize {
        self.sizes(TOP, &[places(0)], &[most])
    }
    pub fn tree(&'static self, size: u64, top: bool) -> Result<Tree, String> {
        let memory = self.tree_buffer(size)?;
        let info = vk::AccelerationStructureCreateInfoKHR::default().buffer(memory.raw).size(size).ty(if top { TOP } else { BOTTOM });
        // SAFETY: plain object creation, in memory of its own.
        unsafe {
            let raw = err("tree", self.trees.create_acceleration_structure(&info, None))?;
            let address = self.trees.get_acceleration_structure_device_address(&vk::AccelerationStructureDeviceAddressInfoKHR::default().acceleration_structure(raw));
            Ok(Tree { gpu: self, raw, _memory: memory, address, size })
        }
    }
}

impl Commands {
    fn build_one(&mut self, ty: vk::AccelerationStructureTypeKHR, to: &Tree, g: &[vk::AccelerationStructureGeometryKHR], n: &[u32], scratch: u64) {
        let info = [vk::AccelerationStructureBuildGeometryInfoKHR::default()
            .ty(ty)
            .flags(QUICK)
            .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
            .dst_acceleration_structure(to.raw)
            .geometries(g)
            .scratch_data(vk::DeviceOrHostAddressKHR { device_address: scratch })];
        let r: Vec<_> = n.iter().map(|n| vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(*n)).collect();
        // SAFETY: recording; what the infos name outlives the call.
        unsafe { self.gpu().trees.cmd_build_acceleration_structures(self.raw(), &info, &[&r[..]]) };
    }
    /// Builds a bottom tree. What it reads and where it works must be ready (`Access::Build`).
    pub fn build(&mut self, to: &Tree, from: &[Triangles], scratch: u64) {
        let g: Vec<_> = from.iter().map(triangles).collect();
        let n: Vec<u32> = from.iter().map(|t| t.count).collect();
        self.build_one(BOTTOM, to, &g, &n, scratch);
    }
    /// Builds a top tree from `count` places (`place`) at an address.
    pub fn build_top(&mut self, to: &Tree, from: u64, count: u32, scratch: u64) {
        self.build_one(TOP, to, &[places(from)], &[count], scratch);
    }
}
