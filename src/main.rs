use esp_idf_svc::hal::delay::{FreeRtos, Ets};
use esp_idf_svc::hal::gpio::*;
use esp_idf_svc::hal::i2c::*;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::prelude::*;
use log::*;

use embedded_graphics::{
    mono_font::{ascii::FONT_6X10, ascii::FONT_9X15_BOLD, MonoTextStyleBuilder},
    pixelcolor::BinaryColor,
    prelude::*,
    text::{Baseline, Text},
    primitives::{PrimitiveStyle, Line},
};
use ssd1306::{prelude::*, I2CDisplayInterface, Ssd1306};

use dht_sensor::{dht11, DhtReading};

use std::sync::{Arc, Mutex};
use embedded_svc::wifi::{ClientConfiguration, Configuration, AuthMethod};
use esp_idf_svc::wifi::{BlockingWifi, EspWifi};
use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::http::server::EspHttpServer;
use esp_idf_svc::http::Method;

const WIFI_SSID: &str = "Livebox-7B70";
const WIFI_PASS: &str = "6wEdp5ayWVY6D2G6jD";

struct MeteoData {
    temp: f32,
    hum: f32,
}

fn main() -> anyhow::Result<()> {
    esp_idf_svc::sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    let peripherals = Peripherals::take()?;
    let sys_loop = EspSystemEventLoop::take()?;
    let nvs = EspDefaultNvsPartition::take()?;

    // --- 1. DEMARRAGE DU WIFI ---
    info!("Connexion au Wi-Fi...");
    let mut wifi = BlockingWifi::wrap(
        EspWifi::new(peripherals.modem, sys_loop.clone(), Some(nvs))?,
        sys_loop,
    )?;

    wifi.set_configuration(&Configuration::Client(ClientConfiguration {
        ssid: WIFI_SSID.try_into().unwrap(),
        password: WIFI_PASS.try_into().unwrap(),
        auth_method: AuthMethod::WPA2Personal,
        ..Default::default()
    }))?;

    wifi.start()?;
    wifi.connect()?;
    wifi.wait_netif_up()?;
    
    let ip_info = wifi.wifi().sta_netif().get_ip_info()?;
    info!("🚀 Wi-Fi Connecté ! IP: {}", ip_info.ip);

    // --- 2. CONFIGURATION DONNEES PARTAGEES ---
    let donnees_meteo = Arc::new(Mutex::new(MeteoData { temp: 0.0, hum: 0.0 }));

    // --- 3. DEMARRAGE DU SERVEUR WEB ---
    let mut server = EspHttpServer::new(&Default::default())?;
    
    let donnees_pour_serveur = donnees_meteo.clone();

    server.fn_handler("/", Method::Get, move |request| {
        let data = donnees_pour_serveur.lock().unwrap();
        
        let html = format!(
            r#"
            <!DOCTYPE html>
            <html>
            <head>
                <meta charset="utf-8">
                <meta http-equiv="refresh" content="5"> <title>Meteo ESP32</title>
                <style>
                    body {{ font-family: sans-serif; text-align: center; padding: 50px; background-color: #222; color: white; }}
                    .box {{ border: 2px solid #4caf50; padding: 20px; display: inline-block; border-radius: 10px; }}
                    h1 {{ color: #4caf50; }}
                    p {{ font-size: 24px; }}
                </style>
            </head>
            <body>
                <div class="box">
                    <h1>Météo Salon 🏠</h1>
                    <p>🌡️ Température: <b>{:.1} °C</b></p>
                    <p>💧 Humidité: <b>{:.1} %</b></p>
                </div>
            </body>
            </html>
            "#,
            data.temp, data.hum
        );

        request.into_ok_response()?.write(html.as_bytes())?;
        Ok::<(), anyhow::Error>(())
    })?;

    let i2c = peripherals.i2c0;
    let sda = peripherals.pins.gpio21;
    let scl = peripherals.pins.gpio22;
    let config = I2cConfig::new().baudrate(400.kHz().into());
    let i2c_driver = I2cDriver::new(i2c, sda, scl, &config)?;

    let interface = I2CDisplayInterface::new(i2c_driver);
    let mut display = Ssd1306::new(interface, DisplaySize128x64, DisplayRotation::Rotate0)
        .into_buffered_graphics_mode();
    display.init().unwrap();

    let style_petit = MonoTextStyleBuilder::new().font(&FONT_6X10).text_color(BinaryColor::On).build();
    let style_gros = MonoTextStyleBuilder::new().font(&FONT_9X15_BOLD).text_color(BinaryColor::On).build();

    let mut dht_pin = PinDriver::input_output_od(peripherals.pins.gpio4)?;
    dht_pin.set_pull(Pull::Up)?; 
    let mut delay = Ets;

    // --- 5. BOUCLE PRINCIPALE ---
    loop {
        match dht11::Reading::read(&mut delay, &mut dht_pin) {
            Ok(lecture) => {
                let t = lecture.temperature;
                let h = lecture.relative_humidity;
                info!("Capteur: {}°C / {}%", t, h);

                // MISE A JOUR DES DONNEES PARTAGEES (Pour le web)
                {
                    let mut data = donnees_meteo.lock().unwrap();
                    data.temp = t as f32; // Conversion simple pour l'exemple
                    data.hum = h as f32;
                }

                // MISE A JOUR ECRAN
                display.clear(BinaryColor::Off).unwrap();
                
                let txt_ip = format!("IP: {}", ip_info.ip);
                Text::with_baseline(&txt_ip, Point::new(20, 0), style_petit, Baseline::Top).draw(&mut display).unwrap();
                
                Line::new(Point::new(0, 12), Point::new(128, 12))
                    .into_styled(PrimitiveStyle::with_stroke(BinaryColor::On, 1))
                    .draw(&mut display).unwrap();

                Text::with_baseline("Temp:", Point::new(0, 25), style_petit, Baseline::Top).draw(&mut display).unwrap();
                let txt_temp = format!("{} C", t);
                Text::with_baseline(&txt_temp, Point::new(50, 23), style_gros, Baseline::Top).draw(&mut display).unwrap();

                Text::with_baseline("Humid:", Point::new(0, 45), style_petit, Baseline::Top).draw(&mut display).unwrap();
                let txt_hum = format!("{} %", h);
                Text::with_baseline(&txt_hum, Point::new(50, 43), style_gros, Baseline::Top).draw(&mut display).unwrap();

                display.flush().unwrap();
            },
            Err(_) => {
            }
        }
        FreeRtos::delay_ms(2000);
    }
}