//! Finds bottlenecks that no setting can fix.
use crate::sys::{AMD, Hardware};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Problem,
    Tip,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Finding {
    pub level: Level,
    pub title: String,
    pub fix: String,
}

fn finding(level: Level, title: impl Into<String>, fix: impl Into<String>) -> Finding {
    Finding { level, title: title.into(), fix: fix.into() }
}

pub fn check(hw: &Hardware, max_hz: u32) -> Vec<Finding> {
    use Level::*;
    let mut out = Vec::new();
    if let Some(gpu) = hw.main_gpu() {
        if gpu.vram_gb < 1.0 {
            out.push(finding(Problem, "No dedicated graphics card found",
                "Integrated graphics share memory with the processor. Use the Max FPS preset and a lower display resolution."));
        } else if !gpu.drives_monitor && hw.gpus.iter().any(|g| g.drives_monitor) {
            out.push(finding(Problem, format!("Your monitor is not connected to the {}", gpu.name),
                "On a desktop, plug the cable into the graphics card instead of the motherboard. On a laptop, switch to dedicated GPU mode if it has one."));
        }
    }
    if let Some((used, all)) = hw.main_gpu().and_then(|g| g.lanes).filter(|(used, all)| *used <= 4 && *all >= 8) {
        out.push(finding(Problem, format!("Your graphics card uses {used} of its {all} PCI Express lanes"),
            "It gets data from the processor more slowly, which costs FPS when the frame rate is high. Put the card in the top slot. If it is there already, the processor may be the limit: some, such as the Ryzen 5 8500G, only have 4 lanes for it."));
    }
    if hw.sticks.len() == 1 && hw.ram_gb >= 4 {
        out.push(finding(Problem, "Memory runs in single channel",
            "Only one memory stick is installed. A second matching stick can raise FPS a lot when the processor is the limit."));
    }
    if let Some(s) = hw.sticks.iter().find(|s| s.running > 0 && s.running < s.rated) {
        out.push(finding(Problem, format!("Memory runs at {} MT/s but is rated for {}", s.running, s.rated),
            "Turn on XMP or EXPO in your BIOS. It is free FPS."));
    }
    if hw.ram_gb > 0 && hw.ram_gb < 12 {
        out.push(finding(Problem, format!("Only {} GB of memory", hw.ram_gb),
            "Fortnite stutters when memory runs out. Close browsers before playing, and upgrade to 16 GB if you can."));
    } else if hw.ram_free_gb < 4.0 && hw.ram_gb > 0 {
        out.push(finding(Tip, format!("{:.1} GB of memory is free", hw.ram_free_gb),
            "Close browsers and other large apps before playing."));
    }
    if let Some(percent) = hw.disk_free_percent.filter(|p| *p < 10) {
        out.push(finding(Problem, format!("Only {percent}% of the Windows drive is free"),
            "Full drives slow down, and the game stutters while it loads. Free up at least a tenth of the drive."));
    }
    if let Some(mbps) = hw.cable_mbps.filter(|m| (1..1000).contains(m)) {
        out.push(finding(Tip, format!("Your network cable runs at {mbps} Mbps"),
            "Most PCs and routers can do 1000. A damaged or very old cable is the usual cause, and it can also lose packets. Try another one."));
    }
    if hw.wifi {
        out.push(finding(Tip, "You are on Wi-Fi",
            "A network cable to the router removes most ping spikes and lost packets. No Wi-Fi setting comes close."));
    }
    if let Some(age) = hw.main_gpu().and_then(|g| g.driver_age_months).filter(|a| *a >= 6) {
        out.push(finding(Tip, format!("Your graphics driver is {age} months old"),
            "New Fortnite seasons often come with driver fixes. Get the current one from the maker of your graphics card."));
    }
    if !hw.overlays.is_empty() {
        out.push(finding(Tip, format!("These apps can draw over your game: {}", hw.overlays.join(", ")),
            "Turn off their in-game overlay in their own settings. In the NVIDIA App, Game Filters alone cost 3% to 15% FPS in tests."));
    }
    if (1..=75).contains(&max_hz) {
        out.push(finding(Tip, format!("This monitor shows at most {max_hz} FPS"),
            "Higher FPS still lowers input delay, but you need a faster monitor to see it."));
    }
    if hw.main_gpu().is_some_and(|g| g.vendor == AMD) {
        out.push(finding(Tip, "Try Radeon Anti-Lag",
            "NVIDIA Reflex does not run on this card. Anti-Lag in the AMD Software app lowers delay, but it can cost FPS, so benchmark both ways."));
    }
    if hw.battery {
        out.push(finding(Tip, "Play with the charger plugged in",
            "Laptops cut processor and graphics speed on battery, whatever the settings say."));
    }
    if hw.memory_integrity {
        out.push(finding(Tip, "Memory Integrity is on",
            "This Windows protection can cost a few percent FPS. It blocks malicious drivers, so no preset turns it off. The switch is on the Deep tweaks page."));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sys::{Gpu, Stick}, tweaks::tests::nvidia_pc};

    #[test]
    fn healthy_pc_has_no_findings() {
        assert_eq!(check(&nvidia_pc(), 144), []);
    }

    #[test]
    fn spots_each_bottleneck() {
        let mut hw = nvidia_pc();
        hw.ram_gb = 8;
        hw.sticks = vec![Stick { rated: 3200, running: 2133 }];
        hw.memory_integrity = true;
        hw.gpus[0].drives_monitor = false;
        hw.gpus.push(Gpu { name: "Radeon 740M".into(), vram_gb: 0.5, vendor: 0x1002, drives_monitor: true, ..Default::default() });
        hw.gpus[0].lanes = Some((4, 16));
        hw.gpus[0].driver_age_months = Some(9);
        hw.cable_mbps = Some(100);
        hw.disk_free_percent = Some(4);
        hw.overlays = vec!["Discord", "Medal"];
        let titles: Vec<String> = check(&hw, 60).into_iter().map(|f| f.title).collect();
        for part in ["not connected to the NVIDIA", "single channel", "2133 MT/s", "Only 8 GB", "at most 60", "Memory Integrity", "4 of its 16", "9 months", "100 Mbps", "4% of", "Discord, Medal"] {
            assert!(titles.iter().any(|t| t.contains(part)), "missing: {part} in {titles:?}");
        }
    }
}
