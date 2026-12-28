//! Graphics cards: how busy, how warm and how full their memory is, from the graphics kernel as Task Manager reads it.
//! No administrator rights and no vendor library are needed.

use std::time::Instant;

use mochi_core::events::GpuStats;
use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
    D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_ADAPTER, D3DKMT_QUERYSTATISTICS_NODE,
    D3DKMT_QUERYSTATISTICS_SEGMENT, D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
    D3DKMTQueryStatistics, KMTQAITYPE_ADAPTERPERFDATA,
};
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};

/// The graphics cards, with what their engines had done at the last sample.
#[derive(Default)]
pub(crate) struct Gpus {
    factory: Option<IDXGIFactory1>,
    /// The one with the most memory of its own first.
    cards: Vec<Card>,
}

struct Card {
    name: String,
    luid: LUID,
    handle: u32,
    memory_total: u64,
    engines: Vec<Engine>,
    /// The parts of its own memory, by number.
    segments: Vec<u32>,
    samples: u32,
}

/// A part of the card that works on its own (3D, copy, video …); there may be a dozen.
struct Engine {
    id: u32,
    /// When it was last asked, and how long it had run by then, in 100 ns ticks.
    at: Instant,
    time: i64,
    /// How many times in a row it had done nothing.
    idle: u32,
}

/// Asking an engine takes about half a millisecond, and most never do anything. One that did nothing this many times is
/// asked only at every `SELDOM`th sample until it works again.
const IDLE: u32 = 3;
const SELDOM: u32 = 5;

impl Gpus {
    pub(crate) fn sample(&mut self) -> Vec<GpuStats> {
        // Windows says so when a card came, went or got another driver.
        if !self.factory.as_ref().is_some_and(|factory| unsafe { factory.IsCurrent() }.as_bool()) {
            self.factory = unsafe { CreateDXGIFactory1() }.ok();
            self.cards = self.factory.as_ref().map(find).unwrap_or_default();
        }
        self.cards.iter_mut().map(Card::sample).collect()
    }

    /// The next sample tells of the time from now on.
    pub(crate) fn restart(&mut self) {
        for card in &mut self.cards {
            for id in 0..card.engines.len() {
                card.engines[id] = card.engine(card.engines[id].id);
            }
        }
    }
}

/// The cards Windows draws with; software ones are left out.
fn find(factory: &IDXGIFactory1) -> Vec<Card> {
    let mut cards: Vec<Card> = Vec::new();
    for index in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else { break };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            continue;
        }
        let name = &desc.Description;
        let end = name.iter().position(|&unit| unit == 0).unwrap_or(name.len());
        let name = String::from_utf16_lossy(&name[..end]).trim().to_string();
        cards.extend(Card::open(name, desc.AdapterLuid, desc.DedicatedVideoMemory as u64));
    }
    cards.sort_by_key(|card| std::cmp::Reverse(card.memory_total));
    cards
}

impl Card {
    fn open(name: String, luid: LUID, memory_total: u64) -> Option<Self> {
        let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, hAdapter: 0 };
        unsafe { D3DKMTOpenAdapterFromLuid(&mut open) }.ok().ok()?;
        let (engines, segments) = (Vec::new(), Vec::new());
        let mut card = Self { name, luid, handle: open.hAdapter, memory_total, engines, segments, samples: 0 };
        let about = card.query(|query| query.Type = D3DKMT_QUERYSTATISTICS_ADAPTER)?;
        // SAFETY: the kernel filled in the member that belongs to D3DKMT_QUERYSTATISTICS_ADAPTER.
        let about = unsafe { about.QueryResult.AdapterInformation };
        card.engines = (0..about.NodeCount).map(|id| card.engine(id)).collect();
        card.segments = (0..about.NbSegments).filter(|&id| card.segment(id).is_some_and(|(own, _)| own)).collect();
        Some(card)
    }

    /// An engine as it is now.
    fn engine(&self, id: u32) -> Engine {
        Engine { id, at: Instant::now(), time: self.running_time(id), idle: 0 }
    }

    fn query(&self, ask: impl FnOnce(&mut D3DKMT_QUERYSTATISTICS)) -> Option<D3DKMT_QUERYSTATISTICS> {
        let mut query = D3DKMT_QUERYSTATISTICS { AdapterLuid: self.luid, ..Default::default() };
        ask(&mut query);
        // The answer is written into the question, although the bindings call it constant.
        unsafe { D3DKMTQueryStatistics((&raw mut query).cast_const()) }.ok().ok()?;
        Some(query)
    }

    /// Whether a part of the memory it uses is its own, not the PC's, and how much of it is in use.
    fn segment(&self, id: u32) -> Option<(bool, u64)> {
        let answer = self.query(|query| {
            query.Type = D3DKMT_QUERYSTATISTICS_SEGMENT;
            query.Anonymous.QuerySegment.SegmentId = id;
        })?;
        // SAFETY: the kernel filled in the member that belongs to D3DKMT_QUERYSTATISTICS_SEGMENT.
        let segment = unsafe { answer.QueryResult.SegmentInformation };
        Some((segment.Aperture == 0, segment.BytesResident))
    }

    /// How long an engine (3D, copy, video …) has run so far, in 100 ns ticks.
    fn running_time(&self, id: u32) -> i64 {
        let answer = self.query(|query| {
            query.Type = D3DKMT_QUERYSTATISTICS_NODE;
            query.Anonymous.QueryNode.NodeId = id;
        });
        // SAFETY: the kernel filled in the member that belongs to D3DKMT_QUERYSTATISTICS_NODE.
        answer.map_or(0, |answer| unsafe { answer.QueryResult.NodeInformation }.GlobalInformation.RunningTime)
    }

    /// Degrees Celsius; None when the driver does not say.
    fn temperature(&self) -> Option<f32> {
        let mut data = D3DKMT_ADAPTER_PERFDATA::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.handle,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: (&raw mut data).cast(),
            PrivateDriverDataSize: size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
        };
        unsafe { D3DKMTQueryAdapterInfo(&mut query) }.ok().ok()?;
        (data.Temperature > 0).then_some(data.Temperature as f32 / 10.0)
    }

    fn sample(&mut self) -> GpuStats {
        self.samples = self.samples.wrapping_add(1);
        let everyone = self.samples.is_multiple_of(SELDOM);
        let mut engines = std::mem::take(&mut self.engines);
        // As in Task Manager, a card is as busy as its busiest engine.
        let mut percent = 0.0f32;
        let mut ran = false;
        for engine in engines.iter_mut().filter(|engine| everyone || engine.idle < IDLE) {
            let (now, time) = (Instant::now(), self.running_time(engine.id));
            let worked = time - engine.time;
            engine.idle = if worked == 0 { engine.idle + 1 } else { 0 };
            ran |= worked != 0;
            percent = percent.max(share(worked, now.duration_since(engine.at).as_nanos() as f64 / 100.0));
            (engine.at, engine.time) = (now, time);
        }
        self.engines = engines;
        GpuStats {
            name: self.name.clone(),
            percent,
            // A card that did nothing may be asleep to save the battery: leave it be.
            temperature: if ran { self.temperature() } else { None },
            memory_used: self.segments.iter().filter_map(|&id| self.segment(id)).map(|(_, used)| used).sum(),
            memory_total: self.memory_total,
        }
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        let _ = unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.handle }) };
    }
}

/// How much of `ticks` an engine worked, 0 to 100.
fn share(worked: i64, ticks: f64) -> f32 {
    if ticks <= 0.0 { 0.0 } else { (100.0 * worked as f64 / ticks).clamp(0.0, 100.0) as f32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_works_part_of_the_time() {
        assert_eq!(share(250, 1000.0), 25.0);
        assert_eq!(share(2000, 1000.0), 100.0);
        assert_eq!(share(-500, 1000.0), 0.0, "a reset driver starts counting again");
        assert_eq!(share(5, 0.0), 0.0);
    }

    #[test]
    fn reads_the_cards_of_this_pc() {
        let mut gpus = Gpus::default();
        // A PC without a graphics card (a build server) has none.
        gpus.sample();
        std::thread::sleep(std::time::Duration::from_millis(100));
        for card in gpus.sample() {
            assert!((0.0..=100.0).contains(&card.percent), "{card:?}");
            assert!(card.temperature.is_none_or(|t| (1.0..130.0).contains(&t)), "{card:?}");
            assert!(!card.name.is_empty(), "{card:?}");
        }
    }
}
