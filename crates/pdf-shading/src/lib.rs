//! Shared PDF shading parsing, modeling, and rasterization utilities.

pub mod color_stops;
pub mod error;
mod free_form_mesh;
pub mod function_shading;
pub mod gradient_geometry;
pub mod gradient_shading;
mod lattice_mesh;
mod mesh;
mod mesh_bit_widths;
mod mesh_config;
mod mesh_decoder;
pub mod model;
pub mod paint;
mod parse;
mod patch_mesh;
mod patch_mesh_kind;
mod patch_mesh_parser;
mod pixel_grid;
pub mod pixel_processor;
pub mod shading_attributes;
