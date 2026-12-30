/* Peripheral definitions and interrupt entry points from avr-libc. */
#include <avr/eeprom.h>
#include <avr/interrupt.h>
#include <avr/io.h>
#include <avr/xmega.h>
#include <stdbool.h>
#include <stdint.h>
#include <util/atomic.h>

#if defined(__AVR_ATxmega128A1U__)
#define HOST_UART USARTF0
#define HOST_PORT PORTF
#define HOST_RX_VECTOR USARTF0_RXC_vect
#define RTS_PORT PORTK
#define RTS PIN0_bm
#define CTS_PORT PORTJ
#define CTS PIN6_bm
#define CTS_CONTROL PORTJ.PIN6CTRL
#define SYNC_UART USARTC1
#define SYNC_PORT PORTC
#define SYNC_PIN PIN6_bm
#define SYNC_CONTROL PORTC.PIN6CTRL
#define SYNC_RX_VECTOR USARTC1_RXC_vect
#define SYNC_EDGE_VECTOR PORTC_INT0_vect
#define CODE_UART USARTD1
#define CODE_PIN PIN7_bm
#define CODE_DRE_VECTOR USARTD1_DRE_vect
#else
#define HOST_UART USARTE0
#define HOST_PORT PORTE
#define HOST_RX_VECTOR USARTE0_RXC_vect
#define RTS_PORT PORTE
#define RTS PIN1_bm
#define CTS_PORT PORTE
#define CTS PIN0_bm
#define CTS_CONTROL PORTE.PIN0CTRL
#if defined(__AVR_ATxmega64A4U__)
#define SYNC_UART USARTD1
#define SYNC_PORT PORTD
#define SYNC_PIN PIN6_bm
#define SYNC_CONTROL PORTD.PIN6CTRL
#define SYNC_RX_VECTOR USARTD1_RXC_vect
#define SYNC_EDGE_VECTOR PORTD_INT0_vect
#else
#define SYNC_UART USARTC0
#define SYNC_PORT PORTC
#define SYNC_PIN PIN2_bm
#define SYNC_CONTROL PORTC.PIN2CTRL
#define SYNC_RX_VECTOR USARTC0_RXC_vect
#define SYNC_EDGE_VECTOR PORTC_INT0_vect
#endif
#define CODE_UART USARTC1
#define CODE_PIN PIN7_bm
#define CODE_DRE_VECTOR USARTC1_DRE_vect
#endif

#define RX_ERRORS (USART_FERR_bm | USART_BUFOVF_bm | USART_PERR_bm)

/* Receive independently of Rust protocol processing at 1 Mbit/s. The
 * uint8_t indices wrap at 256. Leave 63 bytes after deasserting RTS. */
static volatile uint8_t host_rx[256];
static volatile uint8_t host_read, host_write;
static volatile bool host_error;

ISR(HOST_RX_VECTOR)
{
    const uint8_t status = HOST_UART.STATUS;
    const uint8_t byte = HOST_UART.DATA;
    const uint8_t next = host_write + 1;
    if ((status & RX_ERRORS) || next == host_read) {
        host_error = true;
        RTS_PORT.OUTSET = RTS;
        return;
    }
    host_rx[host_write] = byte;
    host_write = next;
    if ((uint8_t)(next - host_read) >= 192)
        RTS_PORT.OUTSET = RTS;
}

/* TCC1 runs at 4 MHz and overflows every 16,384 us. The overflow flag
 * covers reads made before the ISR can service a pending wrap. */
static volatile uint64_t epoch_us;

ISR(TCC1_OVF_vect)
{
    epoch_us += 16384;
}

static uint64_t now_locked(void)
{
    uint16_t count = TCC1.CNT;
    uint64_t epoch = epoch_us;
    if (TCC1.INTFLAGS & TC1_OVFIF_bm) {
        count = TCC1.CNT;
        epoch += 16384;
    }
    return epoch + (count >> 2);
}

void harp_avr_now(uint64_t *result)
{
    uint64_t now;
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        now = now_locked();
    }
    *result = now;
}

struct sync_byte {
    uint64_t received_us;
    uint8_t value;
    bool error;
};

#define SYNC_QUEUE_SIZE 16
static volatile struct sync_byte sync_rx[SYNC_QUEUE_SIZE];
static volatile uint8_t sync_read, sync_write;
static volatile bool sync_overflow;

ISR(SYNC_RX_VECTOR)
{
    const uint8_t status = SYNC_UART.STATUS;
    const uint8_t value = SYNC_UART.DATA;
    const uint8_t next = (sync_write + 1) % SYNC_QUEUE_SIZE;
    if (next == sync_read) {
        sync_overflow = true;
        return;
    }
    uint64_t received_us;
    /* TCC1's 16-bit registers share a temporary register. */
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        received_us = now_locked();
    }
    sync_rx[sync_write].received_us = received_us;
    sync_rx[sync_write].value = value;
    sync_rx[sync_write].error = (status & RX_ERRORS) != 0;
    sync_write = next;
}

/* Negative values are empty (-1) or a framing/overrun fault (-2). */
int16_t harp_avr_sync_read(uint64_t *received_us)
{
    if (sync_overflow) {
        ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
            sync_read = sync_write;
            sync_overflow = false;
        }
        return -2;
    }
    const uint8_t index = sync_read;
    if (index == sync_write)
        return -1;
    *received_us = sync_rx[index].received_us;
    const int16_t byte = sync_rx[index].error ? -2 : sync_rx[index].value;
    sync_read = (index + 1) % SYNC_QUEUE_SIZE;
    return byte;
}

int16_t harp_avr_host_read(void)
{
    int16_t byte = -1;
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        if (host_error) {
            host_error = false;
            host_read = host_write;
            byte = -2;
        } else if (host_read != host_write) {
            byte = host_rx[host_read++];
        }
        if ((uint8_t)(host_write - host_read) < 128)
            RTS_PORT.OUTCLR = RTS;
    }
    return byte;
}

uint8_t harp_avr_host_ready(void)
{
    return (CTS_PORT.IN & CTS) == 0;
}

void harp_avr_host_clear(bool closed)
{
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        host_read = host_write;
        host_error = false;
        if (closed)
            RTS_PORT.OUTSET = RTS;
        else
            RTS_PORT.OUTCLR = RTS;
    }
}

uint8_t harp_avr_host_write(uint8_t byte)
{
    if (!harp_avr_host_ready() || !(HOST_UART.STATUS & USART_DREIF_bm))
        return false;
    HOST_UART.STATUS = USART_TXCIF_bm;
    HOST_UART.DATA = byte;
    return true;
}

uint8_t harp_avr_host_idle(void)
{
    return (HOST_UART.STATUS & USART_TXCIF_bm) != 0;
}

#ifdef HARP_CLOCK_OUTPUT
/* PD3 is USARTD0 TX in generate mode. In repeat mode the high-priority
 * edge interrupt mirrors the input without incurring a UART byte delay. */
static uint8_t clock_role;
static volatile uint8_t clock_frame[6];
static volatile uint8_t clock_index;
static volatile bool clock_sent;

static bool clock_idle(void)
{
    return !clock_sent || (USARTD0.STATUS & USART_TXCIF_bm);
}

static void mirror_sync(void)
{
    if (SYNC_PORT.IN & SYNC_PIN)
        PORTD.OUTSET = PIN3_bm;
    else
        PORTD.OUTCLR = PIN3_bm;
}

ISR(SYNC_EDGE_VECTOR)
{
    mirror_sync();
}

void harp_avr_clock_role(uint8_t role)
{
    if (clock_role == role)
        return;
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        TCC1.INTCTRLB &= ~TC1_CCAINTLVL_gm;
        if (clock_role == 2 && !clock_idle())
            return;
        clock_role = role;
        clock_sent = false;
        SYNC_PORT.INTCTRL = 0;
        USARTD0.CTRLA = 0;
        PORTD.OUTSET = PIN3_bm;
        USARTD0.CTRLB = role == 2 ? USART_TXEN_bm : 0;
        if (role == 1) {
            SYNC_PORT.INTFLAGS = PORT_INT0IF_bm;
            SYNC_PORT.INT0MASK = SYNC_PIN;
            mirror_sync();
            SYNC_PORT.INTCTRL = PORT_INT0LVL_HI_gc;
        }
    }
}

ISR(TCC1_CCA_vect)
{
    TCC1.INTCTRLB &= ~TC1_CCAINTLVL_gm;
    USARTD0.STATUS = USART_TXCIF_bm;
    USARTD0.DATA = clock_frame[0];
    clock_sent = true;
    clock_index = 1;
    USARTD0.CTRLA = USART_DREINTLVL_LO_gc;
}

ISR(USARTD0_DRE_vect)
{
    USARTD0.DATA = clock_frame[clock_index++];
    if (clock_index == sizeof clock_frame)
        USARTD0.CTRLA = 0;
}

void harp_avr_clock_cancel(void)
{
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        TCC1.INTCTRLB &= ~TC1_CCAINTLVL_gm;
    }
}

uint8_t harp_avr_clock_arm(const uint64_t *deadline, const uint8_t *bytes)
{
    const uint64_t start_us = *deadline;
    bool armed = false;
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        TCC1.INTCTRLB &= ~TC1_CCAINTLVL_gm;
        const uint64_t delay = start_us - now_locked();
        if (clock_role == 2 && delay >= 20 && delay < 8192 && clock_idle()) {
            for (uint8_t i = 0; i < sizeof clock_frame; i++)
                clock_frame[i] = bytes[i];
            TCC1.CCA = (uint16_t)start_us << 2;
            TCC1.INTFLAGS = TC1_CCAIF_bm;
            TCC1.INTCTRLB |= TC_CCAINTLVL_MED_gc;
            armed = true;
        }
    }
    return armed;
}
#endif

#ifdef HARP_TIME_CODE
static volatile uint32_t code_second;
static volatile uint8_t code_index;
static volatile bool code_sent;

ISR(TCC1_CCB_vect)
{
    TCC1.INTCTRLB &= ~TC1_CCBINTLVL_gm;
    CODE_UART.STATUS = USART_TXCIF_bm;
    CODE_UART.DATA = (uint8_t)code_second;
    code_sent = true;
    code_index = 1;
    CODE_UART.CTRLA = USART_DREINTLVL_LO_gc;
}

ISR(CODE_DRE_VECTOR)
{
    CODE_UART.DATA = ((const volatile uint8_t *)&code_second)[code_index++];
    if (code_index == sizeof code_second)
        CODE_UART.CTRLA = 0;
}

void harp_avr_code_cancel(void)
{
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        TCC1.INTCTRLB &= ~TC1_CCBINTLVL_gm;
    }
}

uint8_t harp_avr_code_arm(const uint64_t *deadline, uint32_t second, uint16_t baud)
{
    const uint64_t start_us = *deadline;
    bool armed = false;
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        const uint64_t delay = start_us - now_locked();
        const bool idle = !code_sent || (CODE_UART.STATUS & USART_TXCIF_bm);
        if (delay >= 20 && delay < 8192 && idle) {
            code_second = second;
            CODE_UART.BAUDCTRLA = baud;
            CODE_UART.BAUDCTRLB = baud >> 8;
            TCC1.CCB = (uint16_t)start_us << 2;
            TCC1.INTFLAGS = TC1_CCBIF_bm;
            TCC1.INTCTRLB |= TC_CCBINTLVL_MED_gc;
            armed = true;
        }
    }
    return armed;
}
#endif

static void configure_uart(USART_t *uart, uint8_t bsel)
{
    uart->CTRLA = 0;
    uart->CTRLB = 0;
    uart->CTRLC = USART_CHSIZE_8BIT_gc;
    uart->BAUDCTRLA = bsel;
    uart->BAUDCTRLB = 0;
}

void harp_avr_init(void)
{
    cli();
    _PROTECTED_WRITE(WDT.CTRL, WDT_CEN_bm);
#ifdef HARP_BEHAVIOR_HW2
#if !defined(__AVR_ATxmega128A1U__)
#error Behavior HW2 uses an ATxmega128A1U
#endif
    /* Disable the board outputs before waiting for the oscillator. */
    PORTB.OUTSET = PIN5_bm | PIN6_bm;
    PORTB.DIRSET = PIN5_bm | PIN6_bm;
    PORTC.OUTCLR = PIN0_bm | PIN5_bm;
    PORTC.DIRSET = PIN0_bm | PIN5_bm;
    PORTD.OUTCLR = PIN0_bm | PIN6_bm | PIN7_bm;
    PORTD.DIRSET = PIN0_bm | PIN6_bm | PIN7_bm;
    PORTE.OUTCLR = PIN0_bm | PIN6_bm | PIN7_bm;
    PORTE.DIRSET = PIN0_bm | PIN6_bm | PIN7_bm;
    PORTF.OUTCLR = PIN0_bm | PIN6_bm | PIN7_bm;
    PORTF.DIRSET = PIN0_bm | PIN6_bm | PIN7_bm;
    DACB.CTRLA = 0;
#endif
    /* All upstream peripheral maps use the board's 32 MHz external clock. */
    if ((CLK.CTRL & CLK_SCLKSEL_gm) != CLK_SCLKSEL_XOSC_gc) {
        OSC.XOSCCTRL = OSC_XOSCSEL_EXTCLK_gc;
        OSC.CTRL |= OSC_XOSCEN_bm;
        while (!(OSC.STATUS & OSC_XOSCRDY_bm)) {}
        _PROTECTED_WRITE(CLK.CTRL, CLK_SCLKSEL_XOSC_gc);
    }
    _PROTECTED_WRITE(CLK.PSCTRL, CLK_PSADIV_1_gc | CLK_PSBCDIV_1_1_gc);

    RTS_PORT.OUTSET = RTS;
    RTS_PORT.DIRSET = RTS;
    CTS_PORT.DIRCLR = CTS;
    CTS_CONTROL = PORT_OPC_PULLDOWN_gc;

    HOST_PORT.OUTSET = PIN3_bm;
    HOST_PORT.DIRSET = PIN3_bm;
    HOST_PORT.DIRCLR = PIN2_bm;
    HOST_PORT.PIN2CTRL = PORT_OPC_PULLUP_gc;
    configure_uart(&HOST_UART, 1); /* 32 MHz / (16 * 2) */
    HOST_UART.CTRLB = USART_RXEN_bm | USART_TXEN_bm;
    HOST_UART.CTRLA = USART_RXCINTLVL_MED_gc;

    SYNC_PORT.DIRCLR = SYNC_PIN;
    SYNC_CONTROL = PORT_OPC_PULLUP_gc | PORT_ISC_BOTHEDGES_gc;
    configure_uart(&SYNC_UART, 19); /* 32 MHz / (16 * 20) */
    SYNC_UART.CTRLB = USART_RXEN_bm;
    SYNC_UART.CTRLA = USART_RXCINTLVL_MED_gc;

#ifdef HARP_CLOCK_OUTPUT
    PORTD.OUTSET = PIN3_bm;
    PORTD.DIRSET = PIN3_bm;
    configure_uart(&USARTD0, 19);
#endif
#ifdef HARP_TIME_CODE
#if defined(__AVR_ATxmega128A1U__)
    PORTD.OUTSET = CODE_PIN;
    PORTD.DIRSET = CODE_PIN;
#else
    PORTC.OUTSET = CODE_PIN;
    PORTC.DIRSET = CODE_PIN;
#endif
    configure_uart(&CODE_UART, 0);
    CODE_UART.CTRLB = USART_TXEN_bm;
#endif

    TCC1.CTRLA = TC_CLKSEL_OFF_gc;
    TCC1.CTRLFSET = TC_CMD_RESET_gc;
    TCC1.PER = UINT16_MAX;
    TCC1.INTCTRLA = TC_OVFINTLVL_HI_gc;
    TCC1.CTRLA = TC_CLKSEL_DIV8_gc;
    PMIC.CTRL = PMIC_LOLVLEN_bm | PMIC_MEDLVLEN_bm | PMIC_HILVLEN_bm;
    RTS_PORT.OUTCLR = RTS;
    sei();
}

_Noreturn void harp_avr_reset(uint8_t bootloader)
{
    cli();
    if (bootloader) {
        /* The upstream resident loader reads only the final EEPROM byte. */
        eeprom_update_byte((uint8_t *)E2END, 0x11);
        eeprom_busy_wait();
    }
    _PROTECTED_WRITE(RST.CTRL, RST_SWRST_bm);
    for (;;) {}
}
