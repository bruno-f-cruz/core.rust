MEMORY
{
    FLASH : ORIGIN = 0x10000000, LENGTH = 4M
    RAM   : ORIGIN = 0x20000000, LENGTH = 512K
}

SECTIONS
{
    .start_block : ALIGN(4)
    {
        KEEP(*(.start_block))
        KEEP(*(.boot_info))
    } > FLASH
}
INSERT AFTER .vector_table;

_stext = ALIGN(ADDR(.start_block) + SIZEOF(.start_block), 8);
