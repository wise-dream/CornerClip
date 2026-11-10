//! Generates the Dispatch glue for one data-control protocol (ext and wlr share the same shape).

macro_rules! protocol {
    (
        $variant:ident,
        $manager_mod:ident :: $Manager:ident,
        $device_mod:ident :: $Device:ident,
        $offer_mod:ident :: $Offer:ident,
        $source_mod:ident :: $Source:ident $(,)?
    ) => {
        use super::State;
        use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};

        pub(crate) type Manager = $manager_mod::$Manager;
        pub(crate) type Device = $device_mod::$Device;
        pub(crate) type Offer = $offer_mod::$Offer;
        pub(crate) type Source = $source_mod::$Source;

        impl Dispatch<Manager, ()> for State {
            fn event(
                _: &mut Self,
                _: &Manager,
                _: $manager_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }

        impl Dispatch<Device, ()> for State {
            fn event(
                state: &mut Self,
                _: &Device,
                event: $device_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $device_mod::Event::DataOffer { id } => {
                        state.offer_created(id.id(), super::Offer::$variant(id))
                    }
                    $device_mod::Event::Selection { id } => state.selection(id.map(|o| o.id())),
                    $device_mod::Event::Finished => state.finished(),
                    _ => {}
                }
            }

            wayland_client::event_created_child!(State, Device, [
                $device_mod::EVT_DATA_OFFER_OPCODE => (Offer, ()),
            ]);
        }

        impl Dispatch<Offer, ()> for State {
            fn event(
                state: &mut Self,
                offer: &Offer,
                event: $offer_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                if let $offer_mod::Event::Offer { mime_type } = event {
                    state.offer_mime(&offer.id(), mime_type);
                }
            }
        }

        impl Dispatch<Source, ()> for State {
            fn event(
                state: &mut Self,
                source: &Source,
                event: $source_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $source_mod::Event::Send { mime_type, fd } => {
                        state.send(&source.id(), mime_type, fd)
                    }
                    $source_mod::Event::Cancelled => state.cancelled(&source.id()),
                    _ => {}
                }
            }
        }
    };
}
