//! When a printer's transfers may be lent to a new transport. A transport
//! gives them back when it is dropped, but the printer becomes available
//! again only once no transfer is in flight and the interface is released.
//! Until then it is recovering, and recovery is retried.

use core::mem;

/// What a transport leaves behind.
pub trait Resources {
    /// Without blocking, tries to end every transfer still in flight.
    /// Returns whether none is in flight.
    fn settle(&mut self) -> bool;
    /// Releases the claimed interface. Only called once settled. Returns
    /// whether it is released.
    fn release(&mut self) -> bool;
}

/// Resources that are not yet safe to lend.
#[derive(Debug)]
pub struct Recovery<T> {
    resources: T,
    claimed: bool,
}

impl<T: Resources> Recovery<T> {
    /// `claimed`: the interface is still claimed.
    pub fn new(resources: T, claimed: bool) -> Self {
        Self { resources, claimed }
    }

    /// One recovery attempt: the resources once safe, else still recovering.
    pub fn step(mut self) -> Result<T, Self> {
        // An interface with transfers in flight cannot be released.
        if !self.resources.settle() {
            return Err(self);
        }
        if self.claimed {
            if !self.resources.release() {
                return Err(self);
            }
            self.claimed = false;
        }
        Ok(self.resources)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// Lent to a transport, or being recovered.
    InUse,
    /// A transfer is still in flight, or the interface is still claimed.
    Recovering,
}

#[derive(Debug)]
pub enum Availability<T> {
    Available(T),
    Lent,
    Recovering(Recovery<T>),
}

impl<T: Resources> Availability<T> {
    /// Lends the resources if they are available.
    pub fn lend(&mut self) -> Result<T, Unavailable> {
        match mem::replace(self, Self::Lent) {
            Self::Available(resources) => Ok(resources),
            Self::Lent => Err(Unavailable::InUse),
            recovering @ Self::Recovering(_) => {
                *self = recovering;
                Err(Unavailable::Recovering)
            }
        }
    }

    /// Takes recovering resources to try again. They stay lent until
    /// [`Self::restore`].
    pub fn take_recovery(&mut self) -> Option<Recovery<T>> {
        match mem::replace(self, Self::Lent) {
            Self::Recovering(recovery) => Some(recovery),
            other => {
                *self = other;
                None
            }
        }
    }

    /// Takes back lent resources: available if recovered, else recovering.
    pub fn restore(&mut self, resources: Result<T, Recovery<T>>) {
        debug_assert!(self.is_lent(), "restoring resources that were not lent");
        *self = match resources {
            Ok(resources) => Self::Available(resources),
            Err(recovery) => Self::Recovering(recovery),
        };
    }

    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available(_))
    }

    pub fn is_lent(&self) -> bool {
        matches!(self, Self::Lent)
    }

    pub fn is_recovering(&self) -> bool {
        matches!(self, Self::Recovering(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Transfers that complete after `in_flight` polls, and an interface
    /// whose release fails `release_failures` times.
    #[derive(Debug, Default)]
    struct Fake {
        in_flight: u32,
        release_failures: u32,
        released: bool,
        released_in_flight: bool,
        settles: u32,
        releases: u32,
    }

    impl Resources for Fake {
        fn settle(&mut self) -> bool {
            self.settles += 1;
            self.in_flight = self.in_flight.saturating_sub(1);
            self.in_flight == 0
        }

        fn release(&mut self) -> bool {
            self.releases += 1;
            self.released_in_flight |= self.in_flight > 0;
            if self.release_failures > 0 {
                self.release_failures -= 1;
                return false;
            }
            self.released = true;
            true
        }
    }

    fn lent(fake: Fake, claimed: bool) -> Availability<Fake> {
        let mut availability = Availability::Available(fake);
        let fake = availability.lend().unwrap();
        availability.restore(Recovery::new(fake, claimed).step());
        availability
    }

    #[test]
    fn lent_once() {
        let mut availability = Availability::Available(Fake::default());
        let fake = availability.lend().unwrap();
        assert_eq!(availability.lend().unwrap_err(), Unavailable::InUse);
        assert!(availability.take_recovery().is_none());
        assert!(availability.is_lent());
        availability.restore(Recovery::new(fake, true).step());
        let fake = availability.lend().unwrap();
        assert!(fake.released);
    }

    #[test]
    fn unavailable_while_a_transfer_is_in_flight() {
        let mut availability = lent(
            Fake {
                in_flight: 3,
                ..Fake::default()
            },
            true,
        );
        for _ in 0..2 {
            assert_eq!(availability.lend().unwrap_err(), Unavailable::Recovering);
            let recovery = availability.take_recovery().unwrap();
            assert_eq!(availability.lend().unwrap_err(), Unavailable::InUse);
            availability.restore(recovery.step());
        }
        let fake = availability.lend().unwrap();
        assert_eq!((fake.settles, fake.releases), (3, 1));
        assert!(fake.released);
        assert!(!fake.released_in_flight);
    }

    #[test]
    fn unavailable_until_the_interface_is_released() {
        let mut availability = lent(
            Fake {
                release_failures: 2,
                ..Fake::default()
            },
            true,
        );
        assert!(availability.is_recovering());
        let recovery = availability.take_recovery().unwrap();
        availability.restore(recovery.step());
        assert_eq!(availability.lend().unwrap_err(), Unavailable::Recovering);
        let recovery = availability.take_recovery().unwrap();
        availability.restore(recovery.step());
        let fake = availability.lend().unwrap();
        assert_eq!(fake.releases, 3);
        assert!(fake.released);
    }

    #[test]
    fn unclaimed_interface_is_not_released() {
        let mut availability = lent(
            Fake {
                in_flight: 1,
                ..Fake::default()
            },
            false,
        );
        let fake = availability.lend().unwrap();
        assert_eq!((fake.settles, fake.releases), (1, 0));
    }

    #[test]
    fn released_once_even_after_settling_late() {
        let mut availability = lent(
            Fake {
                in_flight: 2,
                release_failures: 1,
                ..Fake::default()
            },
            true,
        );
        // Settles, but the release fails.
        let recovery = availability.take_recovery().unwrap();
        availability.restore(recovery.step());
        assert!(availability.is_recovering());
        // Settled; the release is retried and succeeds.
        let recovery = availability.take_recovery().unwrap();
        availability.restore(recovery.step());
        let fake = availability.lend().unwrap();
        assert_eq!(fake.releases, 2);
        assert!(!fake.released_in_flight);
    }
}
