use crate::image_info::ImageInfo;
use crate::info_json::{IIIFVersion, InfoJSON};
use anyhow::{Error, Result};
use fast_image_resize::{images::Image, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::DynamicImage;
use jpeg_encoder::{ColorType, Encoder};
use log::info;
use std::fs::{create_dir_all, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

pub struct Tiler<'a> {
    image: &'a ImageInfo<'a>,
    version: &'a IIIFVersion,
}

impl<'a> Tiler<'a> {
    pub fn new(image: &'a ImageInfo, version: &'a IIIFVersion) -> Tiler<'a> {
        Tiler { image, version }
    }

    pub fn get_output_dir(&self, p_image_dir: &str) -> String {
        format!("{}/{}", p_image_dir, self.image.id())
    }

    pub fn generate_tiles(&self, image_dir: &str) -> Result<(), Error> {
        self._generate_tiles(image_dir, &self.image.id())?;
        Ok(())
    }

    fn _generate_tiles(&self, image_dir: &str, filename: &str) -> Result<(), Error> {
        let img_dir = format!("{}/{}", image_dir, filename);
        info!("Using {}", self.image);
        info!("Creating full scaled images...");
        self._generate_sizes(&img_dir)?;
        info!("Creating tiles...");
        self._generate_scale_tiles(&img_dir)?;
        Ok(())
    }

    fn _generate_sizes(&self, image_dir: &str) -> Result<(), Error> {
        // Get source image as RGB8
        let src_image = self.image.get_image().get_image().to_rgb8();
        let src_width = src_image.width();
        let src_height = src_image.height();

        // Create source image for fast_image_resize
        let src_fr_image =
            Image::from_vec_u8(src_width, src_height, src_image.into_raw(), PixelType::U8x3)
                .map_err(|e| Error::msg(format!("Failed to create source image: {}", e)))?;

        // Create resizer with bilinear algorithm (fast, good quality)
        let mut resizer = Resizer::new();
        let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(
            fast_image_resize::FilterType::Bilinear,
        ));

        for size in self.image.get_sizes() {
            let dst_width = size.0 as u32;
            let dst_height = size.1 as u32;

            // Create destination image
            let mut dst_image = Image::new(dst_width, dst_height, PixelType::U8x3);

            // Perform resize
            resizer
                .resize(&src_fr_image, &mut dst_image, Some(&options))
                .map_err(|e| Error::msg(format!("Failed to resize image: {}", e)))?;

            let size_str = format!("{},", size.0);
            let output_path = PathBuf::from(image_dir)
                .join("full")
                .join(&size_str)
                .join("0")
                .join("default.jpg");

            save_rgb_jpeg(dst_image.buffer(), dst_width, dst_height, &output_path)?;

            if size.0 == self.image.get_width() && size.1 == self.image.get_height() {
                let max_full_str = if *self.version == IIIFVersion::VERSION3 {
                    "max"
                } else {
                    "full"
                };
                let output_path = PathBuf::from(image_dir)
                    .join("full")
                    .join(max_full_str)
                    .join("0")
                    .join("default.jpg");
                save_rgb_jpeg(dst_image.buffer(), dst_width, dst_height, &output_path)?;
            }
        }
        Ok(())
    }

    fn _generate_scale_tiles(&self, p_image_dir: &str) -> Result<(), Error> {
        // Create resizer once and reuse
        let mut resizer = Resizer::new();
        let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(
            fast_image_resize::FilterType::Bilinear,
        ));

        for scale in self.image.get_scale_factors() {
            //height in units of scale rather than px
            let t_scale_level_width = (self.image.get_width() as f32 / scale as f32).floor() as i32;
            let t_scale_level_height =
                (self.image.get_height() as f32 / scale as f32).floor() as i32;
            //calculate number of tiles along either axis
            let mut t_tile_num_width =
                (t_scale_level_width as f32 / self.image.get_tile_width() as f32).floor() as i32;
            let mut t_tile_num_height =
                (t_scale_level_height as f32 / self.image.get_tile_height() as f32).floor() as i32;
            //add extra images on either axis as needed if the tile size doesn't evenly divide the axis length
            if (t_scale_level_width % self.image.get_tile_width()) != 0 {
                t_tile_num_width += 1;
            }
            if (t_scale_level_height % self.image.get_tile_height()) != 0 {
                t_tile_num_height += 1;
            }

            //make tiles
            for x in 0..t_tile_num_width {
                for y in 0..t_tile_num_height {
                    let tile_x = x * self.image.get_tile_width() * scale;
                    let tile_y = y * self.image.get_tile_height() * scale;
                    let mut scaled_tile_width = self.image.get_tile_width() * scale;
                    let mut tiled_width_calc = self.image.get_tile_width();
                    if tile_x + scaled_tile_width > self.image.get_width() {
                        let new_width = self.image.get_width() - tile_x;
                        scaled_tile_width = new_width;
                        tiled_width_calc = (new_width as f32 / scale as f32).ceil() as i32;
                    }
                    let mut scaled_tile_height = self.image.get_tile_height() * scale;
                    let mut tiled_height_calc = self.image.get_tile_height();
                    if tile_y + scaled_tile_height > self.image.get_height() {
                        let new_height = self.image.get_height() - tile_y;
                        scaled_tile_height = new_height;
                        tiled_height_calc = (new_height as f32 / scale as f32).ceil() as i32;
                    }

                    let url = if *self.version == IIIFVersion::VERSION3 {
                        // formatting path for v3
                        format!(
                            "/{},{},{},{}/{},{}/0/default.jpg",
                            tile_x,
                            tile_y,
                            scaled_tile_width,
                            scaled_tile_height,
                            tiled_width_calc,
                            tiled_height_calc
                        )
                    } else {
                        // formatting path for v2.1
                        format!(
                            "/{},{},{},{}/{},/0/default.jpg",
                            tile_x, tile_y, scaled_tile_width, scaled_tile_height, tiled_width_calc
                        )
                    };

                    let t_output_file = PathBuf::from(format!("{}/{}", p_image_dir, url));

                    // Crop the tile from the source image (using image crate's crop_imm for zero-copy view)
                    let cropped = self
                        .image
                        .get_image()
                        .get_image()
                        .crop_imm(
                            tile_x as u32,
                            tile_y as u32,
                            scaled_tile_width as u32,
                            scaled_tile_height as u32,
                        )
                        .to_rgb8();

                    let src_width = cropped.width();
                    let src_height = cropped.height();
                    let dst_width = tiled_width_calc as u32;
                    let dst_height = tiled_height_calc as u32;

                    // Check if resize is needed
                    if src_width == dst_width && src_height == dst_height {
                        // No resize needed, save directly
                        match save_rgb_jpeg(cropped.as_raw(), src_width, src_height, &t_output_file)
                        {
                            Ok(_) => {}
                            Err(e) => {
                                eprintln!(
                                    "Failed to write: '{:?}' ({},{}) - Error: {}",
                                    t_output_file.display(),
                                    src_width,
                                    src_height,
                                    e
                                );
                            }
                        }
                    } else {
                        // Resize needed - use fast_image_resize
                        let src_fr_image = Image::from_vec_u8(
                            src_width,
                            src_height,
                            cropped.into_raw(),
                            PixelType::U8x3,
                        )
                        .map_err(|e| Error::msg(format!("Failed to create source image: {}", e)))?;

                        let mut dst_image = Image::new(dst_width, dst_height, PixelType::U8x3);

                        resizer
                            .resize(&src_fr_image, &mut dst_image, Some(&options))
                            .map_err(|e| Error::msg(format!("Failed to resize image: {}", e)))?;

                        match save_rgb_jpeg(
                            dst_image.buffer(),
                            dst_width,
                            dst_height,
                            &t_output_file,
                        ) {
                            Ok(_) => {}
                            Err(e) => {
                                eprintln!(
                                    "Failed to write: '{:?}' ({},{}) - Error: {}",
                                    t_output_file.display(),
                                    dst_width,
                                    dst_height,
                                    e
                                );
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    // Tiles a single image, returning the manifest in json form
    pub fn create_image(
        image: &ImageInfo,
        output_dir: &str,
        uri: &str,
        version: &IIIFVersion,
    ) -> Result<String, Error> {
        let tiler = Tiler::new(image, version);
        match tiler.generate_tiles(output_dir) {
            Ok(_) => {}
            Err(e) => return Err(Error::msg(format!("Failed to generate tiles: {}", e))),
        }
        let info = InfoJSON::new(image, uri, version);

        Ok(info.to_json()?)
    }
}

// Fast JPEG saving using jpeg-encoder with SIMD
fn save_rgb_jpeg(rgb_data: &[u8], width: u32, height: u32, path: &Path) -> Result<(), Error> {
    if let Some(parent_dir) = path.parent() {
        create_dir_all(parent_dir)
            .map_err(|_e| Error::msg(format!("Failed to create directory: {:?}", parent_dir)))?;
    }

    let file = File::create(path)
        .map_err(|e| Error::msg(format!("Failed to create file {:?}: {}", path, e)))?;
    let mut writer = BufWriter::new(file);

    // Use jpeg-encoder with quality 80 (good balance of quality and speed)
    let encoder = Encoder::new(&mut writer, 80);
    encoder
        .encode(rgb_data, width as u16, height as u16, ColorType::Rgb)
        .map_err(|e| Error::msg(format!("Failed to encode JPEG {:?}: {}", path, e)))?;

    Ok(())
}

// Keep the old save_image for compatibility if needed elsewhere
#[allow(dead_code)]
fn save_image(image: &DynamicImage, path: &Path) -> Result<(), Error> {
    if let Some(parent_dir) = path.parent() {
        create_dir_all(parent_dir)
            .map_err(|_e| Error::msg(format!("Failed to create directory: {:?}", parent_dir)))?;
    }

    let file = File::create(path)
        .map_err(|e| Error::msg(format!("Failed to create file {:?}: {}", path, e)))?;
    let mut writer = BufWriter::new(file);

    image
        .write_to(&mut writer, image::ImageFormat::Jpeg)
        .map_err(|e| Error::msg(format!("Failed to save image {:?}: {}", path, e)))
}
