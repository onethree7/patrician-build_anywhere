pub(crate) mod facility_id {
    pub(crate) const HUNTING_LODGE: u16 = 0x04;
    pub(crate) const FISHERMANS_HOUSE: u16 = 0x05;
    pub(crate) const BREWERY: u16 = 0x06;
    #[cfg(test)]
    pub(crate) const WORKSHOP: u16 = 0x07;
    pub(crate) const HEMP_FARM: u16 = 0x14;
}

pub(crate) mod town_ground {
    pub(crate) const BORDER: u8 = 0x06;
    pub(crate) const WALL: u8 = 0x09;
    pub(crate) const WALL_2: u8 = 0x0a;
    pub(crate) const COASTAL_BUILDING: u8 = 0x0b;
    pub(crate) const WATER: u8 = 0x0c;
    #[cfg(test)]
    pub(crate) const UNUSABLE: u8 = 0x0d;
    pub(crate) const FISHER_SITE: u8 = 0x0e;
    pub(crate) const WALL_ADJACENT: u8 = 0x11;
    pub(crate) const ENTERPRISE_SITE_INNER_WALLS_IF_ADJACENT: u8 = 0x20;
    #[cfg(test)]
    pub(crate) const ENTERPRISE_SITE: u8 = 0x3b;
    pub(crate) const INNER_SITE: u8 = 0x80;
    #[cfg(test)]
    pub(crate) const STREET_INNER_WALLS: u8 = 0x83;
    #[cfg(test)]
    pub(crate) const STREET_ADJACENT: u8 = 0x84;
    #[cfg(test)]
    pub(crate) const HOUSE_SITE_VERTICAL: u8 = 0xa1;
    #[cfg(test)]
    pub(crate) const HOUSE_SITE_HORIZONTAL: u8 = 0xa2;
}
