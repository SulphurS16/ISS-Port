//! What a driver says of its cards, the pretended ones included (`AMDVLK_NULL_GPU=ALL`): extensions, memory, queues, some limits.
use ash::vk;
fn main() {
    // SAFETY: plain questions to Vulkan.
    unsafe {
        // (A driver named on the command line is loaded itself, without Vulkan's loader in between.)
        let entry = match std::env::args().nth(1) {
            None => ash::Entry::load().unwrap(),
            Some(f) => {
                let l = Box::leak(Box::new(libloading::Library::new(f).unwrap()));
                if let Ok(agree) = l.get::<unsafe extern "system" fn(*mut u32) -> i32>(b"vk_icdNegotiateLoaderICDInterfaceVersion\0") {
                    let mut v = 5u32;
                    println!("the driver's interface: {} of {v}", agree(&mut v));
                }
                let get: libloading::Symbol<vk::PFN_vkGetInstanceProcAddr> = l.get(b"vk_icdGetInstanceProcAddr\0").unwrap();
                ash::Entry::from_static_fn(ash::StaticFn { get_instance_proc_addr: *get })
            }
        };
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
        let i = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None).unwrap();
        for p in i.enumerate_physical_devices().unwrap() {
            let props = i.get_physical_device_properties(p);
            let e = i.enumerate_device_extension_properties(p).unwrap_or_default();
            let m = i.get_physical_device_memory_properties(p);
            println!(
                "{:?}: api {:x}, {} extensions, {} kinds of memory in {} heaps, {} queue families, anisotropy {}, device id {:x}",
                props.device_name_as_c_str().unwrap_or(c"?"), props.api_version, e.len(), m.memory_type_count, m.memory_heap_count, i.get_physical_device_queue_family_properties(p).len(), props.limits.max_sampler_anisotropy, props.device_id
            );
            // What an image takes with and without the use as something its own pass reads: what a card packs its images with lies in there too.
            let names = [ash::ext::attachment_feedback_loop_layout::NAME.as_ptr()];
            let mut on = vk::PhysicalDeviceAttachmentFeedbackLoopLayoutFeaturesEXT::default().attachment_feedback_loop_layout(true);
            if let Ok(d) = i.create_device(p, &vk::DeviceCreateInfo::default().enabled_extension_names(&names).push_next(&mut on), None) {
                use vk::ImageUsageFlags as U;
                for (format, base) in [
                    (vk::Format::R8G8B8A8_UNORM, U::COLOR_ATTACHMENT),
                    (vk::Format::R16G16B16A16_SFLOAT, U::COLOR_ATTACHMENT),
                    (vk::Format::D32_SFLOAT_S8_UINT, U::DEPTH_STENCIL_ATTACHMENT),
                    (vk::Format::D32_SFLOAT, U::DEPTH_STENCIL_ATTACHMENT),
                ] {
                    let size = |more: U| {
                        let info = vk::ImageCreateInfo::default()
                            .image_type(vk::ImageType::TYPE_2D).format(format).extent(vk::Extent3D { width: 2560, height: 1440, depth: 1 }).mip_levels(1).array_layers(1)
                            .samples(vk::SampleCountFlags::TYPE_1).tiling(vk::ImageTiling::OPTIMAL).usage(base | U::SAMPLED | U::TRANSFER_SRC | U::TRANSFER_DST | more);
                        d.create_image(&info, None).map(|x| d.get_image_memory_requirements(x).size as i64).unwrap_or(-1)
                    };
                    let (plain, own) = (size(U::empty()), size(U::ATTACHMENT_FEEDBACK_LOOP_EXT));
                    let (store, both) = if base == U::COLOR_ATTACHMENT { (size(U::STORAGE), size(U::STORAGE | U::ATTACHMENT_FEEDBACK_LOOP_EXT)) } else { (0, 0) };
                    println!("   {format:?}: {plain} bytes, read by its own pass {own}; written by programs too {store} and {both}");
                }
            }
            // (All of them, with a word on the command line that they have in their names.)
            if let Some(w) = std::env::args().nth(2) {
                let l: Vec<String> = e.iter().filter_map(|x| x.extension_name_as_c_str().ok()).map(|n| n.to_string_lossy().into_owned()).filter(|n| n.contains(&w)).collect();
                println!("   {}", l.join(" "));
            }
        }
    }
}
