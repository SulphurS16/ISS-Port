//! What a driver says its cards can do of all this renderer can make use of, the pretended ones included (`AMDVLK_NULL_GPU=<name>:<gfx number>`): offers [<the driver's file>]
//! By this the ways in `Caps` are chosen: which cards go without which of them.
use ash::vk;
fn main() {
    // SAFETY: plain questions to Vulkan.
    unsafe {
        let entry = match std::env::args().nth(1) {
            None => ash::Entry::load().unwrap(),
            Some(f) => {
                let l = Box::leak(Box::new(libloading::Library::new(f).unwrap()));
                if let Ok(agree) = l.get::<unsafe extern "system" fn(*mut u32) -> i32>(b"vk_icdNegotiateLoaderICDInterfaceVersion\0") {
                    agree(&mut 5u32);
                }
                let get: libloading::Symbol<vk::PFN_vkGetInstanceProcAddr> = l.get(b"vk_icdGetInstanceProcAddr\0").unwrap();
                ash::Entry::from_static_fn(ash::StaticFn { get_instance_proc_addr: *get })
            }
        };
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
        let i = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None).unwrap();
        for p in i.enumerate_physical_devices().unwrap() {
            let e = i.enumerate_device_extension_properties(p).unwrap_or_default();
            let (mut fl, mut dr, mut su, mut sz) = (vk::PhysicalDeviceFloatControlsProperties::default(), vk::PhysicalDeviceDriverProperties::default(), vk::PhysicalDeviceSubgroupProperties::default(), vk::PhysicalDeviceSubgroupSizeControlProperties::default());
            let mut p2 = vk::PhysicalDeviceProperties2::default().push_next(&mut fl).push_next(&mut dr).push_next(&mut su).push_next(&mut sz);
            i.get_physical_device_properties2(p, &mut p2);
            let (props, limits) = (p2.properties, p2.properties.limits);
            let (mut f13, mut f12) = (vk::PhysicalDeviceVulkan13Features::default(), vk::PhysicalDeviceVulkan12Features::default());
            let mut f2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut f12).push_next(&mut f13);
            i.get_physical_device_features2(p, &mut f2);
            let f = f2.features;
            println!("{:?} ({}), Vulkan {}.{}", props.device_name_as_c_str().unwrap_or(c"?"), dr.driver_info_as_c_str().unwrap_or(c"?").to_string_lossy(), vk::api_version_major(props.api_version), vk::api_version_minor(props.api_version));
            println!("  lanes {} to {}, usually {}; asks its block of 2x2 in pixel programs {}; group memory {} KB; the inputs of a pixel program {}", sz.min_subgroup_size, sz.max_subgroup_size, su.subgroup_size, su.supported_operations.contains(vk::SubgroupFeatureFlags::QUAD) && su.supported_stages.contains(vk::ShaderStageFlags::FRAGMENT), limits.max_compute_shared_memory_size >> 10, limits.max_fragment_input_components);
            println!("  keeps NaN and infinite {}, flushes tiny numbers {}, 64-bit whole numbers {}, sparse buffers {}, borders {}, depth bounds {}, exact counts {}, two colours {}, draws counted by the card {}, layers {}", fl.shader_signed_zero_inf_nan_preserve_float32, fl.shader_denorm_flush_to_zero_float32, f.shader_int64, f.sparse_residency_buffer != 0 && props.sparse_properties.residency_non_resident_strict != 0, e.iter().any(|x| x.extension_name_as_c_str() == Ok(ash::ext::custom_border_color::NAME)), f.depth_bounds, f.occlusion_query_precise, f.dual_src_blend, f12.draw_indirect_count, f12.shader_output_layer);
            let l = [
                c"VK_KHR_fragment_shader_barycentric", c"VK_KHR_shader_maximal_reconvergence", c"VK_EXT_robustness2", c"VK_EXT_graphics_pipeline_library", c"VK_KHR_pipeline_binary", c"VK_EXT_extended_dynamic_state3", c"VK_EXT_attachment_feedback_loop_layout",
                c"VK_EXT_attachment_feedback_loop_dynamic_state", c"VK_KHR_unified_image_layouts", c"VK_EXT_external_memory_host", c"VK_KHR_present_wait", c"VK_KHR_ray_query", c"VK_EXT_memory_budget", c"VK_KHR_calibrated_timestamps",
            ];
            let (yes, no): (Vec<_>, Vec<_>) = l.iter().map(|n| n.to_string_lossy()).zip(l.iter().map(|n| e.iter().any(|x| x.extension_name_as_c_str() == Ok(*n)))).partition(|x| x.1);
            let names = |l: Vec<(std::borrow::Cow<str>, bool)>| l.into_iter().map(|x| x.0[3..].to_string()).collect::<Vec<_>>().join(", ");
            println!("  has {}\n  lacks {}", names(yes), names(no));
        }
    }
}
